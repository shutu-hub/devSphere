package sfu

import (
	"context"
	"encoding/json"
	"fmt"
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

func snapshotFixtureLeaseRegistry(now time.Time) map[string]uint64 {
	var counts [fixtureLeaseKindCount]uint64
	if node := syncwaveRTC.Load(); node != nil {
		node.mu.RLock()
		for _, session := range node.byID {
			counts[sampledFixtureLease(session.lease, now)]++
		}
		node.mu.RUnlock()
	}
	return fixtureLeaseDistribution(counts)
}

var syncwaveFixtureRenewals struct {
	batches      atomic.Uint64
	failed       atomic.Uint64
	failedSeats  atomic.Uint64
	maxBatchUs   atomic.Uint64
	rounds       atomic.Uint64
	maxRoundUs   atomic.Uint64
	roundsOver1s atomic.Uint64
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
	}
	updateFixtureMax(&syncwaveFixtureRenewals.maxBatchUs, uint64(elapsed.Microseconds()))
}

func recordFixtureRenewalRound(elapsed time.Duration) {
	syncwaveFixtureRenewals.rounds.Add(1)
	if elapsed >= time.Second {
		syncwaveFixtureRenewals.roundsOver1s.Add(1)
	}
	updateFixtureMax(&syncwaveFixtureRenewals.maxRoundUs, uint64(elapsed.Microseconds()))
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

type fixtureWriteSnapshot struct {
	UTC                 time.Time                `json:"utc"`
	Writers             int                      `json:"writers"`
	Denied              uint64                   `json:"lease_denied"`
	Written             uint64                   `json:"positive_write"`
	Zero                uint64                   `json:"zero_write"`
	Errors              uint64                   `json:"write_errors"`
	OriginalDispatched  uint64                   `json:"original_dispatched"`
	OriginalStarted     uint64                   `json:"original_started"`
	OriginalWritten     uint64                   `json:"original_positive_write"`
	OriginalZero        uint64                   `json:"original_zero_write"`
	OriginalErrors      uint64                   `json:"original_write_errors"`
	BlockedPublisher    map[string]uint64        `json:"blocked_publisher"`
	BlockedSubscriber   map[string]uint64        `json:"blocked_subscriber"`
	LiveLeaseRegistry   map[string]uint64        `json:"live_lease_registry"`
	RenewalBatches      uint64                   `json:"renewal_batches"`
	RenewalFailed       uint64                   `json:"renewal_batch_failures"`
	RenewalFailedSeats  uint64                   `json:"renewal_failed_seats"`
	RenewalMaxBatchUs   uint64                   `json:"renewal_max_batch_us"`
	RenewalRounds       uint64                   `json:"renewal_rounds"`
	RenewalMaxRoundUs   uint64                   `json:"renewal_max_round_us"`
	RenewalRoundsOver1s uint64                   `json:"renewal_rounds_over_1s"`
	AudioPath           fixtureAudioPathSnapshot `json:"audio_path"`
}

func snapshotFixtureWrites() fixtureWriteSnapshot {
	now := time.Now()
	snapshot := fixtureWriteSnapshot{
		UTC:                 now.UTC(),
		LiveLeaseRegistry:   snapshotFixtureLeaseRegistry(now),
		RenewalBatches:      syncwaveFixtureRenewals.batches.Load(),
		RenewalFailed:       syncwaveFixtureRenewals.failed.Load(),
		RenewalFailedSeats:  syncwaveFixtureRenewals.failedSeats.Load(),
		RenewalMaxBatchUs:   syncwaveFixtureRenewals.maxBatchUs.Load(),
		RenewalRounds:       syncwaveFixtureRenewals.rounds.Load(),
		RenewalMaxRoundUs:   syncwaveFixtureRenewals.maxRoundUs.Load(),
		RenewalRoundsOver1s: syncwaveFixtureRenewals.roundsOver1s.Load(),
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

func recordFixtureWrites(ctx context.Context, name string, duration time.Duration) {
	file, err := os.Create(name + ".writes.jsonl")
	if err != nil {
		fmt.Fprintln(os.Stderr, "open RTC fixture transport counters:", err)
		return
	}
	defer file.Close()
	encoder := json.NewEncoder(file)
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()
	deadline := time.NewTimer(duration)
	defer deadline.Stop()
	for {
		if err := encoder.Encode(snapshotFixtureWrites()); err != nil {
			fmt.Fprintln(os.Stderr, "write RTC fixture transport counters:", err)
			return
		}
		select {
		case <-ctx.Done():
			return
		case <-deadline.C:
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
		go recordFixtureWrites(ctx, name, time.Duration(seconds-1)*time.Second)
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
