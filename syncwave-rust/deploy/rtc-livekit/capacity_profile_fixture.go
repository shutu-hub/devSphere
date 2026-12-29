package sfu

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptrace"
	"os"
	"path/filepath"
	"runtime/pprof"
	"strconv"
	"sync"
	"sync/atomic"
	"time"

	"github.com/livekit/livekit-server/pkg/sfu/buffer"
)

type syncwaveFixtureWriterProbe struct {
	audio              bool
	denied             atomic.Uint64
	publisherBlocked   [fixtureLeaseKindCount]atomic.Uint64
	subscriberBlocked  [fixtureLeaseKindCount]atomic.Uint64
	written            atomic.Uint64
	zero               atomic.Uint64
	errors             atomic.Uint64
	originalDispatched atomic.Uint64
	originalStarted    atomic.Uint64
	originalWritten    atomic.Uint64
	originalZero       atomic.Uint64
	originalErrors     atomic.Uint64
}

var syncwaveFixtureAudioForward struct {
	enabled         atomic.Bool
	read            atomic.Uint64
	offered         atomic.Uint64
	notWritable     atomic.Uint64
	translationDrop atomic.Uint64
	readWaitUS      atomic.Uint64
	broadcastUS     atomic.Uint64
}

type fixtureAudioPathSnapshot struct {
	Buffer              buffer.SyncwaveFixtureAudioBufferCounts `json:"buffer"`
	ForwarderRead       uint64                                  `json:"forwarder_read"`
	ReadWaitUS          uint64                                  `json:"read_wait_us"`
	BroadcastUS         uint64                                  `json:"broadcast_us"`
	DowntrackOffered    uint64                                  `json:"downtrack_offered"`
	NotWritable         uint64                                  `json:"not_writable"`
	TranslationDrop     uint64                                  `json:"translation_drop"`
	OriginalDispatched  uint64                                  `json:"original_dispatched"`
	OriginalStarted     uint64                                  `json:"original_started"`
	OriginalWritten     uint64                                  `json:"original_positive_write"`
	OriginalZero        uint64                                  `json:"original_zero_write"`
	OriginalWriteErrors uint64                                  `json:"original_write_errors"`
	LeaseDenied         uint64                                  `json:"lease_denied"`
}

type fixtureLeaseKind uint32

const (
	fixtureLeaseUnissued fixtureLeaseKind = iota
	fixtureLeaseMissing
	fixtureLeaseExpired
	fixtureLeaseDenied
	fixtureLeaseClosed
	fixtureLeaseActive
	fixtureLeaseKindCount
)

var fixtureLeaseNames = [fixtureLeaseKindCount]string{
	"unissued", "missing", "expired", "authority_denied", "closed", "active",
}

func sampledFixtureLease(lease *MediaLease, now time.Time) fixtureLeaseKind {
	if lease == nil {
		return fixtureLeaseMissing
	}
	if deadline := lease.deadline.Load(); deadline != nil {
		if now.Before(*deadline) {
			return fixtureLeaseActive
		}
		return fixtureLeaseExpired
	}
	return fixtureLeaseKind(lease.fixtureNullReason.Load())
}

func fixtureLeaseDistribution(counts [fixtureLeaseKindCount]uint64) map[string]uint64 {
	out := make(map[string]uint64, len(counts))
	for i, name := range fixtureLeaseNames {
		out[name] = counts[i]
	}
	return out
}

func snapshotFixtureLeaseRegistry(now time.Time) (map[string]uint64, [syncwaveRenewalShards]uint64) {
	var counts [fixtureLeaseKindCount]uint64
	var shards [syncwaveRenewalShards]uint64
	if node := syncwaveRTC.Load(); node != nil {
		node.mu.RLock()
		for _, session := range node.byID {
			counts[sampledFixtureLease(session.lease, now)]++
			shards[session.renewalShard]++
		}
		node.mu.RUnlock()
	}
	return fixtureLeaseDistribution(counts), shards
}

var syncwaveFixtureRenewals struct {
	batches      atomic.Uint64
	failed       atomic.Uint64
	failedSeats  atomic.Uint64
	maxBatchUs   atomic.Uint64
	rounds       atomic.Uint64
	maxRoundUs   atomic.Uint64
	roundsOver1s atomic.Uint64
	lateTicks    fixtureRenewalDelay
	busyAtTick   fixtureRenewalDelay
	readyDelay   fixtureRenewalDelay
	batchErrors  [fixtureRenewalErrorCount]atomic.Uint64
}

type fixtureRenewalDelay struct {
	maxUs        atomic.Uint64
	overInterval atomic.Uint64
}

type fixtureRenewalDelaySnapshot struct {
	MaxUs        uint64 `json:"max_us"`
	OverInterval uint64 `json:"over_interval"`
}

func (delay *fixtureRenewalDelay) record(elapsed time.Duration) {
	updateFixtureMax(&delay.maxUs, uint64(max(0, elapsed.Microseconds())))
	if elapsed >= syncwaveRenewalInterval {
		delay.overInterval.Add(1)
	}
}

func (delay *fixtureRenewalDelay) snapshot() fixtureRenewalDelaySnapshot {
	return fixtureRenewalDelaySnapshot{MaxUs: delay.maxUs.Load(), OverInterval: delay.overInterval.Load()}
}

const (
	fixtureRenewalUnavailable = iota
	fixtureRenewalDenied
	fixtureRenewalExpired
	fixtureRenewalOther
	fixtureRenewalErrorCount
)

func recordFixtureRenewalError(err error) {
	category := fixtureRenewalOther
	switch err.Error() {
	case "RTC authority unavailable":
		category = fixtureRenewalUnavailable
	case "RTC authority denied the request":
		category = fixtureRenewalDenied
	case "RTC authority response expired":
		category = fixtureRenewalExpired
	}
	syncwaveFixtureRenewals.batchErrors[category].Add(1)
}

func updateFixtureMax(target *atomic.Uint64, value uint64) {
	for current := target.Load(); value > current; current = target.Load() {
		if target.CompareAndSwap(current, value) {
			return
		}
	}
}

func recordFixtureRenewalBatch(elapsed time.Duration, seats int, err error) {
	syncwaveFixtureRenewals.batches.Add(1)
	if err != nil {
		syncwaveFixtureRenewals.failed.Add(1)
		syncwaveFixtureRenewals.failedSeats.Add(uint64(seats))
		recordFixtureRenewalError(err)
	}
	updateFixtureMax(&syncwaveFixtureRenewals.maxBatchUs, uint64(elapsed.Microseconds()))
}

func recordFixtureRenewalRound(scheduled, previousFinished, started, finished time.Time) {
	elapsed := finished.Sub(started)
	syncwaveFixtureRenewals.rounds.Add(1)
	if elapsed >= time.Second {
		syncwaveFixtureRenewals.roundsOver1s.Add(1)
	}
	updateFixtureMax(&syncwaveFixtureRenewals.maxRoundUs, uint64(elapsed.Microseconds()))
	syncwaveFixtureRenewals.lateTicks.record(started.Sub(scheduled))
	ready := scheduled
	if previousFinished.After(scheduled) {
		syncwaveFixtureRenewals.busyAtTick.record(previousFinished.Sub(scheduled))
		ready = previousFinished
	}
	syncwaveFixtureRenewals.readyDelay.record(started.Sub(ready))
}

const (
	fixtureRenewalStarted = iota
	fixtureRenewalGetConn
	fixtureRenewalGotConn
	fixtureRenewalWroteRequest
	fixtureRenewalFirstByte
	fixtureRenewalHeadersRead
	fixtureRenewalBodyRead
	fixtureRenewalSettled
	fixtureRenewalPointCount
)

var fixtureRenewalPoints = [fixtureRenewalPointCount]string{
	"started", "get_conn", "got_conn", "wrote_request", "first_byte", "headers_read", "body_read", "settled",
}

type fixtureRenewalHTTPDuration struct {
	count   atomic.Uint64
	totalUs atomic.Uint64
	delay   fixtureRenewalDelay
}

type fixtureRenewalHTTPDurationSnapshot struct {
	fixtureRenewalDelaySnapshot
	Count   uint64 `json:"count"`
	TotalUs uint64 `json:"total_us"`
}

func (d *fixtureRenewalHTTPDuration) record(elapsed time.Duration) {
	d.count.Add(1)
	d.totalUs.Add(uint64(elapsed.Microseconds()))
	d.delay.record(elapsed)
}

func (d *fixtureRenewalHTTPDuration) snapshot() fixtureRenewalHTTPDurationSnapshot {
	return fixtureRenewalHTTPDurationSnapshot{d.delay.snapshot(), d.count.Load(), d.totalUs.Load()}
}

var syncwaveFixtureRenewalHTTP struct {
	phases        [fixtureRenewalPointCount - 1]fixtureRenewalHTTPDuration
	failedAfter   [fixtureRenewalPointCount]fixtureRenewalHTTPDuration
	deadlines     atomic.Uint64
	cancellations atomic.Uint64
	otherFailures atomic.Uint64
	outOfOrder    atomic.Uint64
}

type fixtureRenewalHTTP struct {
	mu     sync.Mutex // HTTP transport callbacks may run concurrently.
	points [fixtureRenewalPointCount]time.Time
}

func newFixtureRenewalHTTP(started time.Time) *fixtureRenewalHTTP {
	if !syncwaveFixtureWriters.enabled.Load() {
		return nil
	}
	trace := &fixtureRenewalHTTP{}
	trace.points[fixtureRenewalStarted] = started
	return trace
}

func (trace *fixtureRenewalHTTP) mark(point int, reached bool) {
	if trace == nil || !reached {
		return
	}
	now := time.Now()
	trace.mu.Lock()
	if trace.points[point].IsZero() || now.Before(trace.points[point]) {
		trace.points[point] = now
	}
	trace.mu.Unlock()
}

func (trace *fixtureRenewalHTTP) attach(request *http.Request) *http.Request {
	return request.WithContext(httptrace.WithClientTrace(request.Context(), &httptrace.ClientTrace{
		GetConn:              func(string) { trace.mark(fixtureRenewalGetConn, true) },
		GotConn:              func(httptrace.GotConnInfo) { trace.mark(fixtureRenewalGotConn, true) },
		WroteRequest:         func(info httptrace.WroteRequestInfo) { trace.mark(fixtureRenewalWroteRequest, info.Err == nil) },
		GotFirstResponseByte: func() { trace.mark(fixtureRenewalFirstByte, true) },
	}))
}

func (trace *fixtureRenewalHTTP) recordFailure(err error) {
	if trace == nil {
		return
	}
	switch {
	case errors.Is(err, context.DeadlineExceeded):
		syncwaveFixtureRenewalHTTP.deadlines.Add(1)
	case errors.Is(err, context.Canceled):
		syncwaveFixtureRenewalHTTP.cancellations.Add(1)
	default:
		syncwaveFixtureRenewalHTTP.otherFailures.Add(1)
	}
	now := time.Now()
	trace.mu.Lock()
	for point := fixtureRenewalHeadersRead - 1; point >= fixtureRenewalStarted; point-- {
		at := trace.points[point]
		if !at.IsZero() && !at.After(now) {
			syncwaveFixtureRenewalHTTP.failedAfter[point].record(now.Sub(at))
			break
		}
	}
	trace.mu.Unlock()
}

func (trace *fixtureRenewalHTTP) finish() {
	trace.mu.Lock()
	points := trace.points
	trace.mu.Unlock()
	for index := range syncwaveFixtureRenewalHTTP.phases {
		from, until := points[index], points[index+1]
		if from.IsZero() || until.IsZero() {
			continue
		}
		if until.Before(from) {
			syncwaveFixtureRenewalHTTP.outOfOrder.Add(1)
			continue
		}
		syncwaveFixtureRenewalHTTP.phases[index].record(until.Sub(from))
	}
}

type fixtureRenewalHTTPSnapshot struct {
	Phases        map[string]fixtureRenewalHTTPDurationSnapshot `json:"phases"`
	FailedAfter   map[string]fixtureRenewalHTTPDurationSnapshot `json:"failed_after"`
	Deadlines     uint64                                        `json:"deadline_errors"`
	Cancellations uint64                                        `json:"cancellations"`
	OtherFailures uint64                                        `json:"other_errors"`
	OutOfOrder    uint64                                        `json:"out_of_order_intervals"`
}

func snapshotFixtureRenewalHTTP() fixtureRenewalHTTPSnapshot {
	snapshot := fixtureRenewalHTTPSnapshot{
		Phases:        make(map[string]fixtureRenewalHTTPDurationSnapshot, fixtureRenewalPointCount-1),
		FailedAfter:   make(map[string]fixtureRenewalHTTPDurationSnapshot, fixtureRenewalHeadersRead),
		Deadlines:     syncwaveFixtureRenewalHTTP.deadlines.Load(),
		Cancellations: syncwaveFixtureRenewalHTTP.cancellations.Load(),
		OtherFailures: syncwaveFixtureRenewalHTTP.otherFailures.Load(),
		OutOfOrder:    syncwaveFixtureRenewalHTTP.outOfOrder.Load(),
	}
	for index := range syncwaveFixtureRenewalHTTP.phases {
		name := fixtureRenewalPoints[index] + "_to_" + fixtureRenewalPoints[index+1]
		snapshot.Phases[name] = syncwaveFixtureRenewalHTTP.phases[index].snapshot()
	}
	for index, name := range fixtureRenewalPoints[:fixtureRenewalHeadersRead] {
		snapshot.FailedAfter[name] = syncwaveFixtureRenewalHTTP.failedAfter[index].snapshot()
	}
	return snapshot
}

var syncwaveFixtureWriters struct {
	enabled atomic.Bool
	mu      sync.Mutex
	probes  []*syncwaveFixtureWriterProbe
}

func newSyncwaveFixtureWriterProbe(audio bool) *syncwaveFixtureWriterProbe {
	if !syncwaveFixtureWriters.enabled.Load() {
		return nil
	}
	probe := &syncwaveFixtureWriterProbe{audio: audio}
	syncwaveFixtureWriters.mu.Lock()
	syncwaveFixtureWriters.probes = append(syncwaveFixtureWriters.probes, probe)
	syncwaveFixtureWriters.mu.Unlock()
	return probe
}

func (p *syncwaveFixtureWriterProbe) recordDenied(publisher, subscriber *MediaLease, now time.Time) {
	if p != nil {
		p.denied.Add(1)
		p.publisherBlocked[sampledFixtureLease(publisher, now)].Add(1)
		p.subscriberBlocked[sampledFixtureLease(subscriber, now)].Add(1)
	}
}

func (p *syncwaveFixtureWriterProbe) recordWrite(n int, err error) {
	if p == nil {
		return
	}
	switch {
	case err != nil:
		p.errors.Add(1)
	case n == 0:
		p.zero.Add(1)
	default:
		p.written.Add(1)
	}
}

func (w *syncwaveScopedWriter) SyncwaveFixtureOriginalStarted() {
	w.fixtureProbe.originalStarted.Add(1)
}

func (w *syncwaveScopedWriter) SyncwaveFixtureOriginalCompleted(n int, err error) {
	switch {
	case err != nil:
		w.fixtureProbe.originalErrors.Add(1)
	case n == 0:
		w.fixtureProbe.originalZero.Add(1)
	default:
		w.fixtureProbe.originalWritten.Add(1)
	}
}

type fixtureRenewalSnapshot struct {
	UTC                 time.Time                     `json:"utc"`
	LiveLeaseRegistry   map[string]uint64             `json:"live_lease_registry"`
	LeaseSeatsByShard   [syncwaveRenewalShards]uint64 `json:"lease_seats_by_shard"`
	RenewalBatches      uint64                        `json:"renewal_batches"`
	RenewalFailed       uint64                        `json:"renewal_batch_failures"`
	RenewalFailedSeats  uint64                        `json:"renewal_failed_seats"`
	RenewalMaxBatchUs   uint64                        `json:"renewal_max_batch_us"`
	RenewalRounds       uint64                        `json:"renewal_rounds"`
	RenewalMaxRoundUs   uint64                        `json:"renewal_max_round_us"`
	RenewalRoundsOver1s uint64                        `json:"renewal_rounds_over_1s"`
	RenewalLateTicks    fixtureRenewalDelaySnapshot   `json:"renewal_late_ticks"`
	RenewalBusyAtTick   fixtureRenewalDelaySnapshot   `json:"renewal_busy_at_tick"`
	RenewalReadyDelay   fixtureRenewalDelaySnapshot   `json:"renewal_ready_delay"`
	RenewalBatchErrors  map[string]uint64             `json:"renewal_batch_errors"`
	RenewalHTTP         fixtureRenewalHTTPSnapshot    `json:"renewal_http"`
}

func snapshotFixtureRenewals() fixtureRenewalSnapshot {
	now := time.Now()
	leases, shards := snapshotFixtureLeaseRegistry(now)
	return fixtureRenewalSnapshot{
		UTC:                 now.UTC(),
		LiveLeaseRegistry:   leases,
		LeaseSeatsByShard:   shards,
		RenewalBatches:      syncwaveFixtureRenewals.batches.Load(),
		RenewalFailed:       syncwaveFixtureRenewals.failed.Load(),
		RenewalFailedSeats:  syncwaveFixtureRenewals.failedSeats.Load(),
		RenewalMaxBatchUs:   syncwaveFixtureRenewals.maxBatchUs.Load(),
		RenewalRounds:       syncwaveFixtureRenewals.rounds.Load(),
		RenewalMaxRoundUs:   syncwaveFixtureRenewals.maxRoundUs.Load(),
		RenewalRoundsOver1s: syncwaveFixtureRenewals.roundsOver1s.Load(),
		RenewalLateTicks:    syncwaveFixtureRenewals.lateTicks.snapshot(),
		RenewalBusyAtTick:   syncwaveFixtureRenewals.busyAtTick.snapshot(),
		RenewalReadyDelay:   syncwaveFixtureRenewals.readyDelay.snapshot(),
		RenewalHTTP:         snapshotFixtureRenewalHTTP(),
		RenewalBatchErrors: map[string]uint64{
			"unavailable": syncwaveFixtureRenewals.batchErrors[fixtureRenewalUnavailable].Load(),
			"denied":      syncwaveFixtureRenewals.batchErrors[fixtureRenewalDenied].Load(),
			"expired":     syncwaveFixtureRenewals.batchErrors[fixtureRenewalExpired].Load(),
			"other":       syncwaveFixtureRenewals.batchErrors[fixtureRenewalOther].Load(),
		},
	}
}

type fixtureWriteSnapshot struct {
	fixtureRenewalSnapshot
	Writers            int                      `json:"writers"`
	Denied             uint64                   `json:"lease_denied"`
	Written            uint64                   `json:"positive_write"`
	Zero               uint64                   `json:"zero_write"`
	Errors             uint64                   `json:"write_errors"`
	OriginalDispatched uint64                   `json:"original_dispatched"`
	OriginalStarted    uint64                   `json:"original_started"`
	OriginalWritten    uint64                   `json:"original_positive_write"`
	OriginalZero       uint64                   `json:"original_zero_write"`
	OriginalErrors     uint64                   `json:"original_write_errors"`
	BlockedPublisher   map[string]uint64        `json:"blocked_publisher"`
	BlockedSubscriber  map[string]uint64        `json:"blocked_subscriber"`
	AudioPath          fixtureAudioPathSnapshot `json:"audio_path"`
}

func snapshotFixtureWrites() fixtureWriteSnapshot {
	snapshot := fixtureWriteSnapshot{
		fixtureRenewalSnapshot: snapshotFixtureRenewals(),
		AudioPath: fixtureAudioPathSnapshot{
			Buffer:           buffer.SyncwaveFixtureAudioBufferSnapshot(),
			ForwarderRead:    syncwaveFixtureAudioForward.read.Load(),
			ReadWaitUS:       syncwaveFixtureAudioForward.readWaitUS.Load(),
			BroadcastUS:      syncwaveFixtureAudioForward.broadcastUS.Load(),
			DowntrackOffered: syncwaveFixtureAudioForward.offered.Load(),
			NotWritable:      syncwaveFixtureAudioForward.notWritable.Load(),
			TranslationDrop:  syncwaveFixtureAudioForward.translationDrop.Load(),
		},
	}
	syncwaveFixtureWriters.mu.Lock()
	defer syncwaveFixtureWriters.mu.Unlock()
	probes := syncwaveFixtureWriters.probes
	snapshot.Writers = len(probes)
	var publishers, subscribers [fixtureLeaseKindCount]uint64
	for _, probe := range probes {
		snapshot.Denied += probe.denied.Load()
		snapshot.Written += probe.written.Load()
		snapshot.Zero += probe.zero.Load()
		snapshot.Errors += probe.errors.Load()
		snapshot.OriginalWritten += probe.originalWritten.Load()
		snapshot.OriginalZero += probe.originalZero.Load()
		snapshot.OriginalErrors += probe.originalErrors.Load()
		snapshot.OriginalStarted += probe.originalStarted.Load()
		snapshot.OriginalDispatched += probe.originalDispatched.Load()
		if probe.audio {
			snapshot.AudioPath.OriginalDispatched += probe.originalDispatched.Load()
			snapshot.AudioPath.OriginalStarted += probe.originalStarted.Load()
			snapshot.AudioPath.OriginalWritten += probe.originalWritten.Load()
			snapshot.AudioPath.OriginalZero += probe.originalZero.Load()
			snapshot.AudioPath.OriginalWriteErrors += probe.originalErrors.Load()
			snapshot.AudioPath.LeaseDenied += probe.denied.Load()
		}
		for kind := range publishers {
			publishers[kind] += probe.publisherBlocked[kind].Load()
			subscribers[kind] += probe.subscriberBlocked[kind].Load()
		}
	}
	snapshot.BlockedPublisher = fixtureLeaseDistribution(publishers)
	snapshot.BlockedSubscriber = fixtureLeaseDistribution(subscribers)
	return snapshot
}

func recordFixtureSnapshots[T any](ctx context.Context, path string, take func() T) {
	file, err := os.Create(path)
	if err != nil {
		fmt.Fprintln(os.Stderr, "open RTC fixture transport counters:", err)
		return
	}
	defer file.Close()
	encoder := json.NewEncoder(file)
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()
	for {
		if err := encoder.Encode(take()); err != nil {
			fmt.Fprintln(os.Stderr, "write RTC fixture transport counters:", err)
			return
		}
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}

// StartSyncwaveFixtureProfile is included only in the local capacity diagnostic build.
func StartSyncwaveFixtureProfile(ctx context.Context) {
	name := os.Getenv("SYNCWAVE_RTC_FIXTURE_PROFILE_NAME")
	if name == "" {
		return
	}
	seconds, err := strconv.Atoi(os.Getenv("SYNCWAVE_RTC_FIXTURE_PROFILE_SECONDS"))
	if err != nil || seconds < 2 {
		fmt.Fprintln(os.Stderr, "invalid RTC fixture profile interval")
		return
	}
	syncwaveFixtureWriters.enabled.Store(true)
	go func() {
		waiting, cancel := context.WithTimeout(ctx, 75*time.Second)
		defer cancel()
		go recordFixtureSnapshots(waiting, name+".renewal-preparation.jsonl", snapshotFixtureRenewals)
		marker := filepath.Join(filepath.Dir(name), "begin-profile")
		ticker := time.NewTicker(20 * time.Millisecond)
		defer ticker.Stop()
		for {
			if _, err := os.Stat(marker); err == nil {
				break
			}
			select {
			case <-waiting.Done():
				return
			case <-ticker.C:
			}
		}
		cancel()
		buffer.EnableSyncwaveFixtureAudioBuffer()
		syncwaveFixtureAudioForward.enabled.Store(true)
		go func() {
			window, stop := context.WithTimeout(ctx, time.Duration(seconds-1)*time.Second)
			defer stop()
			recordFixtureSnapshots(window, name+".writes.jsonl", snapshotFixtureWrites)
		}()
		cpu, err := os.Create(name + ".cpu.pprof")
		if err != nil {
			fmt.Fprintln(os.Stderr, "open RTC fixture CPU profile:", err)
			return
		}
		defer cpu.Close()
		if err := pprof.StartCPUProfile(cpu); err != nil {
			fmt.Fprintln(os.Stderr, "start RTC fixture CPU profile:", err)
			return
		}
		timer := time.NewTimer(time.Duration(min(7, seconds-1)) * time.Second)
		defer timer.Stop()
		select {
		case <-ctx.Done():
		case <-timer.C:
		}
		pprof.StopCPUProfile()
		stacks, err := os.Create(name + ".goroutines.txt")
		if err != nil {
			fmt.Fprintln(os.Stderr, "open RTC fixture goroutine profile:", err)
			return
		}
		defer stacks.Close()
		if err := pprof.Lookup("goroutine").WriteTo(stacks, 1); err != nil {
			fmt.Fprintln(os.Stderr, "write RTC fixture goroutine profile:", err)
		}
	}()
}
