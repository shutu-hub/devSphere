package test

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"github.com/livekit/livekit-server/pkg/rtc/types"
	testclient "github.com/livekit/livekit-server/test/client"
	"github.com/livekit/protocol/livekit"
	"github.com/pion/rtp"
	"github.com/pion/rtp/codecs"
	"github.com/pion/webrtc/v4"
	"github.com/pion/webrtc/v4/pkg/media"
	"github.com/stretchr/testify/require"
	"google.golang.org/protobuf/proto"
)

type mediaLoadSource struct {
	Codec   string
	Packets []struct {
		DurationUs int
		Keyframe   bool
		Data       []byte
	}
}

func readMediaLoadSource(t *testing.T, dir, name, codec string, frames, duration int) mediaLoadSource {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(dir, name+".json"))
	require.NoError(t, err)
	var source mediaLoadSource
	require.NoError(t, json.Unmarshal(data, &source))
	require.Equal(t, codec, source.Codec)
	require.Len(t, source.Packets, frames)
	require.True(t, source.Packets[0].Keyframe)
	for _, packet := range source.Packets {
		require.Equal(t, duration, packet.DurationUs)
		require.NotEmpty(t, packet.Data)
	}
	return source
}

type mediaCounters struct {
	packets int
	frames  int
	bytes   int
}

type mediaReceiver struct {
	lock sync.Mutex
	ssrc map[uint32]mediaCounters
}

func (r *mediaReceiver) observe(packet *rtp.Packet) bool {
	r.lock.Lock()
	defer r.lock.Unlock()
	counts := r.ssrc[packet.SSRC]
	counts.packets++
	counts.bytes += len(packet.Payload)
	if packet.Marker {
		counts.frames++
	}
	r.ssrc[packet.SSRC] = counts
	return true
}

func (r *mediaReceiver) counts(source webrtc.SSRC) mediaCounters {
	r.lock.Lock()
	defer r.lock.Unlock()
	return r.ssrc[uint32(source)]
}

type mediaLoadWriter struct {
	track     *webrtc.TrackLocalStaticSample
	opusTrack *webrtc.TrackLocalStaticRTP
	opus      fixedOpusRTP
	source    mediaLoadSource
	id        string
	index     int
	samples   atomic.Uint64
	clock     *mediaLoadClock
}

type fixedOpusRTP struct {
	packet rtp.Packet
	ticks  uint32
}

func newFixedOpusRTP(sequence uint16, timestamp, ticks uint32) fixedOpusRTP {
	return fixedOpusRTP{
		packet: rtp.Packet{Header: rtp.Header{
			Version: 2, Marker: true, SequenceNumber: sequence, Timestamp: timestamp,
		}},
		ticks: ticks,
	}
}

func (p *fixedOpusRTP) sample(payload []byte) *rtp.Packet {
	p.packet.Payload = append(p.packet.Payload[:0], payload...)
	return &p.packet
}

func (p *fixedOpusRTP) advance() {
	p.packet.SequenceNumber++
	p.packet.Timestamp += p.ticks
}

func (w *mediaLoadWriter) write(payload []byte, period time.Duration) error {
	if w.opusTrack == nil {
		return w.track.WriteSample(media.Sample{Data: payload, Duration: period})
	}
	err := w.opusTrack.WriteRTP(w.opus.sample(payload))
	w.opus.advance()
	return err
}

func TestSyncwaveFixedOpusRTPMatchesPionPayloadAndTimeline(t *testing.T) {
	const ticks = 960
	const start = ^uint32(0) - ticks + 1
	const seq = ^uint16(0)
	original := rtp.NewPacketizerWithOptions(1200, &codecs.OpusPayloader{},
		rtp.NewFixedSequencer(seq), 48000, rtp.WithTimestamp(start))
	fixed := newFixedOpusRTP(seq, start, ticks)
	for _, frame := range [][]byte{{0x78, 1, 2}, {0x78, 3}, {0x78, 4, 5, 6}} {
		want := original.Packetize(frame, ticks)
		require.Len(t, want, 1)
		got := fixed.sample(frame)
		require.Equal(t, want[0].Header, got.Header)
		require.Equal(t, want[0].Payload, got.Payload)
		got.Payload[0] ^= 0xff
		require.Equal(t, byte(0x78), frame[0], "the reusable packet may not mutate the source")
		fixed.advance()
	}
}

type mediaLoadClock struct {
	period  time.Duration
	pending chan *mediaLoadWriter
	phase   *time.Duration
	ticks   atomic.Uint64
	missed  atomic.Uint64
	wakeNS  atomic.Uint64
	writeNS atomic.Uint64
}

const sourceClockPhaseSlots = 64

func nextClockPhase(now time.Time, period, phase time.Duration) time.Time {
	offset := (phase - time.Duration(now.UnixNano()%int64(period)) + period) % period
	if offset == 0 {
		offset = period
	}
	return now.Add(offset)
}

func lastDueClockPhase(expected, now time.Time, period time.Duration) time.Time {
	return expected.Add(max(0, now.Sub(expected)/period) * period)
}

func TestSyncwaveSourceClockPhaseSkipsWithoutReplay(t *testing.T) {
	now := time.Unix(100, int64(8*time.Millisecond))
	period := 20 * time.Millisecond
	phase := 3 * time.Millisecond
	first := nextClockPhase(now, period, phase)
	require.Equal(t, 15*time.Millisecond, first.Sub(now))
	require.Equal(t, int64(phase), first.UnixNano()%int64(period))
	require.Equal(t, first.Add(period), nextClockPhase(first, period, phase))
	woken := first.Add(3*period + time.Millisecond)
	due := lastDueClockPhase(first, woken, period)
	require.Equal(t, first.Add(3*period), due)
	require.Equal(t, period-time.Millisecond, due.Add(period).Sub(woken))
}

type mediaLoadClockCounts struct {
	ticks, missed, wakeNS, writeNS uint64
}

func (c *mediaLoadClock) counts() mediaLoadClockCounts {
	return mediaLoadClockCounts{c.ticks.Load(), c.missed.Load(), c.wakeNS.Load(), c.writeNS.Load()}
}

func (c *mediaLoadClock) run(ctx context.Context, active []*mediaLoadWriter, writeErrors chan<- error) {
	if len(active) == 0 {
		select {
		case <-ctx.Done():
			return
		case writer := <-c.pending:
			active = append(active, writer)
		}
	}
	var ticks <-chan time.Time
	var timer *time.Timer
	var expected time.Time
	if c.phase != nil {
		expected = nextClockPhase(time.Now(), c.period, *c.phase)
		timer = time.NewTimer(time.Until(expected))
		ticks = timer.C
		defer timer.Stop()
	} else {
		ticker := time.NewTicker(c.period)
		ticks = ticker.C
		defer ticker.Stop()
	}
	var previous time.Time
	for {
		select {
		case <-ctx.Done():
			return
		case writer := <-c.pending:
			active = append(active, writer)
		case scheduled := <-ticks:
			if ctx.Err() != nil {
				return
			}
			workStarted := time.Now()
			if timer != nil {
				scheduled = lastDueClockPhase(expected, workStarted, c.period)
				expected = scheduled.Add(c.period)
			}
			c.ticks.Add(1)
			c.wakeNS.Add(uint64(max(0, workStarted.Sub(scheduled))))
			if !previous.IsZero() {
				if steps := scheduled.Sub(previous) / c.period; steps > 1 {
					c.missed.Add(uint64(steps - 1))
				}
			}
			previous = scheduled
			current := active[:0]
			for _, writer := range active {
				if ctx.Err() != nil {
					return
				}
				packet := writer.source.Packets[writer.index]
				if err := writer.write(packet.Data, c.period); err != nil {
					writeErrors <- fmt.Errorf("%s: write media: %w", writer.id, err)
					continue
				}
				writer.index = (writer.index + 1) % len(writer.source.Packets)
				writer.samples.Add(1)
				current = append(current, writer)
			}
			c.writeNS.Add(uint64(time.Since(workStarted)))
			clear(active[len(current):])
			active = current
			if len(active) == 0 && c.pending == nil {
				return
			}
			if timer != nil {
				timer.Reset(time.Until(expected))
			}
		}
	}
}

func newRoomSourceClock(ctx context.Context, source mediaLoadSource, tracks, phaseSlot int, writeErrors chan<- error) *mediaLoadClock {
	clock := &mediaLoadClock{
		period:  time.Duration(source.Packets[0].DurationUs) * time.Microsecond,
		pending: make(chan *mediaLoadWriter, tracks),
	}
	if phaseSlot >= 0 {
		phase := time.Duration(phaseSlot) * clock.period / sourceClockPhaseSlots
		clock.phase = &phase
	}
	go clock.run(ctx, nil, writeErrors)
	return clock
}

func roomSourceClocks(ctx context.Context, source mediaLoadSource, tracks, perClock, roomWithPhase int, writeErrors chan<- error) []*mediaLoadClock {
	result := make([]*mediaLoadClock, tracks)
	if perClock == 0 {
		return result
	}
	for start := 0; start < tracks; start += perClock {
		stop := min(tracks, start+perClock)
		phaseSlot := -1
		if roomWithPhase >= 0 {
			phaseSlot = (roomWithPhase*29 + (start/perClock)*11) % sourceClockPhaseSlots
		}
		clock := newRoomSourceClock(ctx, source, stop-start, phaseSlot, writeErrors)
		for seat := start; seat < stop; seat++ {
			result[seat] = clock
		}
	}
	return result
}

func publishLoadSource(ctx context.Context, peer *quotaPeer, kind livekit.TrackSource, id string, source mediaLoadSource, sharedClock *mediaLoadClock, writeErrors chan<- error, fixedOpus bool) (*mediaLoadWriter, error) {
	codec := webrtc.RTPCodecCapability{MimeType: source.Codec, ClockRate: 90000}
	if source.Codec == "audio/opus" {
		codec.ClockRate = 48000
		codec.Channels = 2
	}
	writer := &mediaLoadWriter{source: source, id: id, clock: sharedClock}
	peer.source.Store(int32(kind))
	var err error
	if fixedOpus {
		if source.Codec != "audio/opus" {
			return nil, fmt.Errorf("fixed Opus packetization requires an Opus source")
		}
		writer.opusTrack, err = webrtc.NewTrackLocalStaticRTP(codec, id, id)
		if err != nil {
			return nil, fmt.Errorf("cannot create local %s track", id)
		}
		ticks := uint32(uint64(source.Packets[0].DurationUs) * uint64(codec.ClockRate) / 1_000_000)
		writer.opus = newFixedOpusRTP(uint16(rand.Uint32()), rand.Uint32(), ticks)
		err = peer.client.SyncwaveAddStaticRTPFixture(writer.opusTrack)
	} else {
		writer.track, err = webrtc.NewTrackLocalStaticSample(codec, id, id)
		if err != nil {
			return nil, fmt.Errorf("cannot create local %s track", id)
		}
		_, err = peer.client.AddTrack(writer.track, "", testclient.AddTrackNoWriter())
	}
	if err != nil {
		reason := "add_track"
		if strings.Contains(err.Error(), "after timeout") {
			reason = "publish_ack_timeout"
		}
		return nil, fmt.Errorf("%s: %s", id, reason)
	}
	if writer.clock == nil {
		writer.clock = &mediaLoadClock{period: time.Duration(source.Packets[0].DurationUs) * time.Microsecond}
		go writer.clock.run(ctx, []*mediaLoadWriter{writer}, writeErrors)
	} else {
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case sharedClock.pending <- writer:
		}
	}
	return writer, nil
}

type mediaProfile struct {
	seats, cameras int
	share          bool
}

type mediaSources struct {
	voice, camera, share mediaLoadSource
}

type roomGrant struct {
	Room                int
	Port                int
	MediaIP             string    `json:"media_ip"`
	MediaUDPRange       [2]uint16 `json:"media_udp_range"`
	FixedOpusRTP        bool      `json:"fixed_opus_rtp"`
	StaggerVoiceClocks  bool      `json:"stagger_voice_clocks"`
	Profile             string
	JoinDelayMs         int64 `json:"join_delay_ms"`
	PublishDelayMs      int64 `json:"publish_delay_ms"`
	SeatJoinParallel    int   `json:"seat_join_parallel"`
	SeatPublishParallel int   `json:"seat_publish_parallel"`
	WorkerSeatLimit     int   `json:"worker_seat_limit"`
	Tokens              []string
	DeferPublish        bool `json:"defer_publish"`
	GracefulLeave       bool `json:"graceful_leave"`
	RoomSourceClock     bool `json:"room_source_clock"`
	SourceClockSeats    int  `json:"source_clock_seats"`
	SoakSampleSeconds   int  `json:"soak_sample_seconds"`
	SoakRetirable       bool `json:"soak_retirable"`
}

func loadProfile(t *testing.T, name string) mediaProfile {
	t.Helper()
	switch name {
	case "direct-audio":
		return mediaProfile{seats: 2}
	case "direct-video":
		return mediaProfile{seats: 2, cameras: 2}
	case "group":
		return mediaProfile{seats: 16, cameras: 8, share: true}
	default:
		t.Fatal("unknown capacity profile")
		return mediaProfile{}
	}
}

const sharedWindowClockTolerance = 250 * time.Millisecond

func waitForSharedMediaWindow(input *json.Decoder, marker string, observation bool) (time.Time, error) {
	fmt.Println(marker)
	var millis int64
	if err := input.Decode(&millis); err != nil {
		return time.Time{}, fmt.Errorf("read scheduled window: %w", err)
	}
	target := time.UnixMilli(millis)
	delay := time.Until(target)
	maxLead := 3 * time.Second
	if observation {
		maxLead = 8 * time.Second
	}
	if delay < -sharedWindowClockTolerance || delay > maxLead {
		return time.Time{}, fmt.Errorf("scheduled window outside clock tolerance: delay=%v", delay)
	}
	if observation {
		fmt.Printf("SYNCWAVE_RTC_STEADY_ARMED scheduled_unix_ms=%d\n", millis)
	}
	time.Sleep(time.Until(target))
	return target, nil
}

func TestSyncwaveSteadyWindowRejectsLateInstructions(t *testing.T) {
	start := time.Now().Add(-time.Second).UnixMilli()
	decoder := json.NewDecoder(strings.NewReader(strconv.FormatInt(start, 10)))
	_, err := waitForSharedMediaWindow(decoder, "SYNCWAVE_RTC_WORKER_READY", true)
	require.ErrorContains(t, err, "scheduled window outside clock tolerance")
}

func loadRoomSources(t *testing.T, profile mediaProfile) mediaSources {
	t.Helper()
	dir := os.Getenv("SYNCWAVE_RTC_MEDIA_LOAD_SOURCES")
	require.NotEmpty(t, dir)
	sources := mediaSources{voice: readMediaLoadSource(t, dir, "voice", "audio/opus", 100, 20000)}
	if profile.cameras > 0 {
		sources.camera = readMediaLoadSource(t, dir, "camera-360p", "video/VP8", 50, 40000)
	}
	if profile.share {
		sources.share = readMediaLoadSource(t, dir, "screen-720p", "video/VP8", 20, 100000)
	}
	return sources
}

type capacityPeer struct {
	*quotaPeer
	conn     *websocket.Conn
	leaveAck chan struct{}
	readDone chan struct{}
}

func openCapacityPeer(ctx context.Context, room, seat, port int, token string, filter func(*rtp.Packet) bool) (*capacityPeer, error) {
	fixture, opts := mediaFixturePeer(true, filter)
	peer := &capacityPeer{quotaPeer: fixture, leaveAck: make(chan struct{}, 1), readDone: make(chan struct{})}
	observe := opts.SignalResponseInterceptor
	opts.SignalResponseInterceptor = func(response *livekit.SignalResponse, next testclient.SignalResponseHandler) error {
		if leave := response.GetLeave(); leave != nil && leave.GetReason() == livekit.DisconnectReason_CLIENT_INITIATED {
			select {
			case peer.leaveAck <- struct{}{}:
			default:
			}
		}
		return observe(response, next)
	}
	testRTCServicePathToTestClientOptions(testRTCServicePathv1, opts)
	join, err := proto.Marshal(&livekit.JoinRequest{
		ClientInfo:         &livekit.ClientInfo{Os: runtime.GOOS, Sdk: livekit.ClientInfo_GO, Protocol: int32(types.CurrentProtocol)},
		ConnectionSettings: &livekit.ConnectionSettings{AutoSubscribe: true, AutoSubscribeDataTrack: &opts.AutoSubscribeDataTrack},
	})
	if err != nil {
		return nil, fmt.Errorf("marshal capacity join request: %w", err)
	}
	wrapped, err := proto.Marshal(&livekit.WrappedJoinRequest{JoinRequest: join})
	if err != nil {
		return nil, fmt.Errorf("marshal capacity join envelope: %w", err)
	}
	url := fmt.Sprintf("ws://localhost:%d%s?join_request=%s", port, opts.RTCServicePath, base64.URLEncoding.EncodeToString(wrapped))
	headers := make(http.Header)
	testclient.SetAuthorizationToken(headers, token)
	conn, response, err := websocket.DefaultDialer.DialContext(ctx, url, headers)
	if err != nil {
		status := 0
		if response != nil {
			status = response.StatusCode
			if response.Body != nil {
				_ = response.Body.Close()
			}
		}
		fmt.Printf("SYNCWAVE_RTC_ADMISSION_FAILED room=%d seat=%d status=%d utc=%s\n", room, seat, status, time.Now().UTC().Format(time.RFC3339Nano))
		return nil, fmt.Errorf("capacity WebSocket upgrade failed (HTTP %d)", status)
	}
	client, err := testclient.NewRTCClient(conn, opts.UseJoinRequestQueryParam, opts)
	if err != nil {
		_ = conn.Close()
		return nil, fmt.Errorf("capacity WebSocket opened but the RTC client failed to start")
	}
	peer.conn = conn
	peer.client = client
	go func() {
		defer close(peer.readDone)
		_ = client.Run()
	}()
	return peer, nil
}

func waitCapacityLeaves(room int, peers []*capacityPeer) int {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	closeDone := make(chan struct{})
	go func() {
		defer close(closeDone)
		<-ctx.Done()
		for _, peer := range peers {
			if peer != nil {
				_ = peer.conn.Close()
			}
		}
	}()
	defer func() {
		cancel()
		<-closeDone
	}()

	results := make([]string, len(peers))
	var pending sync.WaitGroup
	for seat, peer := range peers {
		if peer == nil {
			continue
		}
		pending.Go(func() {
			err := peer.client.SendRequest(&livekit.SignalRequest{
				Message: &livekit.SignalRequest_Leave{Leave: &livekit.LeaveRequest{
					Reason: livekit.DisconnectReason_CLIENT_INITIATED,
					Action: livekit.LeaveRequest_DISCONNECT,
				}},
			})
			if err != nil {
				results[seat] = "send_failed"
				return
			}
			select {
			case <-peer.leaveAck:
				results[seat] = "acked"
			case <-peer.readDone:
				select {
				case <-peer.leaveAck:
					results[seat] = "acked"
				default:
					results[seat] = "closed"
				}
			case <-ctx.Done():
				results[seat] = "timed_out"
			}
		})
	}
	pending.Wait()
	counts := make(map[string]int)
	for _, result := range results {
		counts[result]++
	}
	fmt.Printf("SYNCWAVE_RTC_LEAVE room=%d seats=%d acked=%d failed=%d closed=%d timed_out=%d\n",
		room, len(results)-counts[""], counts["acked"], counts["send_failed"], counts["closed"], counts["timed_out"])
	return counts["acked"]
}

func capacitySeatOperations(ctx context.Context, seats, parallel int, slots chan struct{}, action func(int) error) []error {
	parallel = min(seats, max(1, parallel))
	errs := make([]error, seats)
	for first := 0; first < seats; first += parallel {
		last := min(first+parallel, seats)
		var batch sync.WaitGroup
		for i := first; i < last; i++ {
			batch.Go(func() {
				if parallel > 1 && slots != nil {
					select {
					case slots <- struct{}{}:
						defer func() { <-slots }()
					case <-ctx.Done():
						errs[i] = ctx.Err()
						return
					}
				}
				errs[i] = action(i)
			})
		}
		batch.Wait()
		for _, err := range errs[first:last] {
			if err != nil {
				return errs
			}
		}
	}
	return errs
}

func waitForCapacityTransport(client *testclient.RTCClient, room, seat int) error {
	if client.WaitUntilConnected(5*time.Second) == nil {
		return nil
	}
	fmt.Printf("SYNCWAVE_RTC_TRANSPORT_FAILED room=%d seat=%d reason=timeout\n", room, seat)
	return fmt.Errorf("capacity media transport did not connect within five seconds")
}

func TestSyncwaveFullRoomSources(t *testing.T) {
	var tokens []string
	require.NoError(t, json.Unmarshal([]byte(os.Getenv("SYNCWAVE_RTC_QUOTA_TOKENS")), &tokens))
	profile := mediaProfile{seats: 16, cameras: 8, share: true}
	grant := roomGrant{Port: candidateControlPort(t, "SYNCWAVE_RTC_P0_FIRST_PORT"), Tokens: tokens}
	verifyRoomSources(t, context.Background(), profile, loadRoomSources(t, profile), grant, 0, 3, nil, nil, nil, nil)
}

func TestSyncwaveConcurrentRoomSources(t *testing.T) {
	input := json.NewDecoder(os.Stdin)
	var grants []roomGrant
	require.NoError(t, input.Decode(&grants))
	require.NotEmpty(t, grants)
	seconds, err := strconv.Atoi(os.Getenv("SYNCWAVE_RTC_MEDIA_LOAD_SECONDS"))
	require.NoError(t, err)
	require.Positive(t, seconds)
	defaultProfile := os.Getenv("SYNCWAVE_RTC_MEDIA_LOAD_PROFILE")
	deferPublish := grants[0].DeferPublish
	profiles := make([]mediaProfile, len(grants))
	var sourceProfile mediaProfile
	for index, grant := range grants {
		require.Equal(t, deferPublish, grant.DeferPublish, "inconsistent publication scheduling")
		name := grant.Profile
		if name == "" {
			name = defaultProfile
		}
		profile := loadProfile(t, name)
		profiles[index] = profile
		sourceProfile.cameras = max(sourceProfile.cameras, profile.cameras)
		sourceProfile.share = sourceProfile.share || profile.share
	}
	sources := loadRoomSources(t, sourceProfile)
	limit := grants[0].WorkerSeatLimit
	if limit == 0 {
		limit = 32
	}
	require.True(t, limit >= 1 && limit <= 32, "invalid capacity worker seat limit")
	joinSlots := make(chan struct{}, limit)
	publishSlots := make(chan struct{}, limit)
	ready := make(chan bool, len(grants))
	start := make(chan struct{})
	transportReady := make(chan bool, len(grants))
	publishStart := make(chan struct{})
	window, endWindow := context.WithCancel(context.Background())
	runtimeDone := make(chan struct{})
	t.Cleanup(func() {
		endWindow()
		<-runtimeDone
	})
	roomScopes := make(map[int]context.Context)
	retirable := make(map[int]context.CancelCauseFunc)
	for _, grant := range grants {
		if grant.SoakRetirable {
			require.True(t, grant.SoakSampleSeconds > 0 && grant.GracefulLeave, "planned retirement requires soak samples and graceful leave")
			_, alreadyAssigned := roomScopes[grant.Room]
			require.False(t, alreadyAssigned, "duplicate retirable room")
			roomScopes[grant.Room], retirable[grant.Room] = context.WithCancelCause(window)
		}
	}
	var allReady atomic.Bool
	var publishAllowed atomic.Bool
	go func() {
		started := false
		defer func() {
			if !started {
				close(start)
			}
			close(runtimeDone)
		}()
		deadline := time.NewTimer(50 * time.Second)
		defer deadline.Stop()
		awaitRooms := func(reports <-chan bool) bool {
			for range grants {
				select {
				case ok := <-reports:
					if !ok {
						return false
					}
				case <-deadline.C:
					return false
				}
			}
			return true
		}
		if deferPublish {
			if awaitRooms(transportReady) {
				if _, err := waitForSharedMediaWindow(input, "SYNCWAVE_RTC_WORKER_TRANSPORT_READY", false); err == nil {
					publishAllowed.Store(true)
				} else {
					fmt.Printf("SYNCWAVE_RTC_PUBLISH_BARRIER_ERROR %v\n", err)
				}
			}
			close(publishStart)
			if !publishAllowed.Load() {
				return
			}
		}
		if !awaitRooms(ready) {
			return
		}
		target, err := waitForSharedMediaWindow(input, "SYNCWAVE_RTC_WORKER_READY", true)
		if err != nil {
			fmt.Printf("SYNCWAVE_RTC_BARRIER_ERROR %v\n", err)
			return
		}
		startTime := time.Now()
		if offset := startTime.Sub(target); offset > sharedWindowClockTolerance || offset < -sharedWindowClockTolerance {
			fmt.Printf("SYNCWAVE_RTC_BARRIER_ERROR window start outside clock tolerance: offset=%v\n", offset)
			return
		}
		allReady.Store(true)
		started = true
		close(start)
		fmt.Printf("SYNCWAVE_RTC_WINDOW_START utc=%s rooms=%d seconds=%d worker=%s\n", startTime.UTC().Format(time.RFC3339Nano), len(grants), seconds, os.Getenv("SYNCWAVE_RTC_MEDIA_LOAD_WORKER"))
		fmt.Printf("SYNCWAVE_RTC_STEADY_STARTED unix_ms=%d\n", startTime.UnixMilli())
		go func() {
			if err := readSoakRoomCommands(input, retirable); !errors.Is(err, io.EOF) {
				fmt.Println("SYNCWAVE_RTC_SOAK_CONTROL_REJECTED")
			}
			endWindow()
		}()
		observeWorkerRuntime(window, startTime, time.Duration(seconds)*time.Second)
	}()
	for index, grant := range grants {
		profile := profiles[index]
		roomWindow := window
		if scope, ok := roomScopes[grant.Room]; ok {
			roomWindow = scope
		}
		t.Run(fmt.Sprintf("room-%d", grant.Room), func(t *testing.T) {
			t.Parallel()
			arrived := false
			transportArrived := !deferPublish
			defer func() {
				if !transportArrived {
					transportReady <- false
				}
				if !arrived {
					ready <- false
				}
			}()
			if grant.JoinDelayMs > 0 {
				time.Sleep(time.Duration(grant.JoinDelayMs) * time.Millisecond)
			}
			var startPublishing func()
			if deferPublish {
				startPublishing = func() {
					transportArrived = true
					transportReady <- true
					<-publishStart
					require.True(t, publishAllowed.Load(), "capacity publication could not start because at least one room failed to connect")
				}
			}
			verifyRoomSources(t, roomWindow, profile, sources, grant, grant.Room, seconds, joinSlots, publishSlots, startPublishing, func() {
				arrived = true
				ready <- true
				<-start
				require.True(t, allReady.Load(), "full-capacity observation did not start because at least one room failed to prepare")
			})
		})
	}
}

type publisherSource struct {
	id   livekit.ParticipantID
	kind string
}

type soakRetirementEvidence struct {
	Room           int       `json:"room"`
	Windows        int       `json:"windows"`
	FailingWindows int       `json:"failing_windows"`
	ObservedUntil  time.Time `json:"observed_until_utc"`
	ClosedAt       time.Time `json:"closed_at_utc"`
	Seats          int       `json:"seats"`
	LeaveAcks      int       `json:"leave_acks"`
}

func observeRoomSoak(
	t *testing.T, window context.Context, profile mediaProfile, room, seconds, sampleSeconds int, mediaIP string,
	mediaPorts [2]uint16,
	clients []*testclient.RTCClient, receivers []*mediaReceiver, writers map[publisherSource]*mediaLoadWriter,
	previous []map[webrtc.SSRC]mediaCounters, priorWrites map[publisherSource]uint64, screenPublisher livekit.ParticipantID,
	expectedTracks func(int) int, writeErrors <-chan error,
) *soakRetirementEvidence {
	t.Helper()
	seats, cameras := profile.seats, profile.cameras
	require.True(t, sampleSeconds > 0 && seconds%sampleSeconds == 0, "invalid soak sample interval")
	type totals struct {
		Sources         int    `json:"sources"`
		SourceDeficits  int    `json:"source_deficits"`
		Subscriptions   int    `json:"subscriptions"`
		ReceiveDeficits int    `json:"receive_deficits"`
		RTPPackets      int    `json:"rtp_packets"`
		FrameMarkers    int    `json:"frame_markers"`
		PayloadBytes    int    `json:"payload_bytes"`
		InputSamples    uint64 `json:"input_samples"`
	}
	intervals := seconds / sampleSeconds
	lastReceived := make([]map[webrtc.SSRC]mediaCounters, seats)
	for seat, tracks := range previous {
		lastReceived[seat] = make(map[webrtc.SSRC]mediaCounters, len(tracks))
		for id, counts := range tracks {
			lastReceived[seat][id] = counts
		}
	}
	lastWritten := make(map[publisherSource]uint64, len(priorWrites))
	for key, value := range priorWrites {
		lastWritten[key] = value
	}
	period := time.Duration(sampleSeconds) * time.Second
	thresholds := map[string]int{"voice": sampleSeconds * 100 / 3,
		"camera": sampleSeconds * 40 / 3, "screen": sampleSeconds * 6}
	expected := map[string]int{"voice": seats * (seats - 1), "camera": cameras * (seats - 1), "screen": 0}
	if profile.share {
		expected["screen"] = seats - 1
	}
	started := time.Now()
	last := started
	var failing, observedWriteErrors int
	for index := 1; index <= intervals; index++ {
		due := started.Add(time.Duration(index) * period)
		timer := time.NewTimer(time.Until(due))
		select {
		case <-window.Done():
			timer.Stop()
			if errors.Is(context.Cause(window), errSoakRoomRetired) {
				if index == 1 || failing > 0 {
					t.Errorf("room %d retired without a valid observed prefix: windows=%d invalid=%d", room, index-1, failing)
				}
				return &soakRetirementEvidence{Room: room, Windows: index - 1, FailingWindows: failing, ObservedUntil: last.UTC(), Seats: seats}
			}
			t.Fatal("capacity controller disconnected before the soak observation ended")
		case <-timer.C:
		}
		now := time.Now()
		counts := map[string]*totals{"voice": {}, "camera": {}, "screen": {}}
		for key, writer := range writers {
			total := counts[key.kind]
			current := writer.samples.Load()
			total.Sources++
			delta := current - lastWritten[key]
			total.InputSamples += delta
			if delta < uint64(thresholds[key.kind]) {
				total.SourceDeficits++
			}
			lastWritten[key] = current
		}
		graphChanged := false
		routeMatched := mediaIP != ""
		for seat, client := range clients {
			routeMatched = routeMatched && client.SyncwaveCapacityUDPRouteFixture(mediaIP, mediaPorts)
			trackCount := 0
			for publisher, items := range client.SubscribedTracks() {
				for _, track := range items {
					trackCount++
					kind := "camera"
					if track.Kind() == webrtc.RTPCodecTypeAudio {
						kind = "voice"
					} else if publisher == screenPublisher {
						kind = "screen"
					}
					id := track.SSRC()
					before, existed := lastReceived[seat][id]
					_, original := previous[seat][id]
					total := counts[kind]
					total.Subscriptions++
					if !existed || !original {
						graphChanged = true
						total.ReceiveDeficits++
						continue
					}
					current := receivers[seat].counts(id)
					lastReceived[seat][id] = current
					packets := current.packets - before.packets
					frames := current.frames - before.frames
					total.RTPPackets += packets
					total.FrameMarkers += frames
					total.PayloadBytes += current.bytes - before.bytes
					amount := frames
					if kind == "voice" {
						amount = packets
					}
					if amount < thresholds[kind] {
						total.ReceiveDeficits++
					}
				}
			}
			graphChanged = graphChanged || trackCount != expectedTracks(seat)
		}
		late := now.Sub(due)
		passed := routeMatched && !graphChanged && late < period
		for kind, total := range counts {
			passed = passed && total.Subscriptions == expected[kind] && total.SourceDeficits == 0 && total.ReceiveDeficits == 0
		}
		newWriteErrors := len(writeErrors)
		for consumed := 0; consumed < newWriteErrors; consumed++ {
			<-writeErrors
		}
		observedWriteErrors += newWriteErrors
		passed = passed && newWriteErrors == 0
		if !passed {
			failing++
		}
		data, err := json.Marshal(map[string]any{
			"room": room, "seats": seats, "cameras": cameras, "screen": profile.share, "index": index,
			"utc": now.UTC(), "started_utc": started.UTC(), "elapsed_ms": now.Sub(started).Milliseconds(), "interval_ms": now.Sub(last).Milliseconds(),
			"late_ms": late.Milliseconds(), "period_seconds": sampleSeconds,
			"graph_changed": graphChanged, "route_matched": routeMatched, "source_write_errors": newWriteErrors, "passed": passed, "media": counts,
		})
		require.NoError(t, err)
		fmt.Printf("SYNCWAVE_RTC_SOAK_SAMPLE %s\n", data)
		last = now
	}
	if failing > 0 {
		t.Errorf("soak room %d had %d/%d invalid windows and %d source write errors", room, failing, intervals, observedWriteErrors)
	}
	return nil
}

func waitCapacityGraph(ctx context.Context, ready func() bool) error {
	deadline, cancel := context.WithTimeout(ctx, 12*time.Second)
	defer cancel()
	ticker := time.NewTicker(50 * time.Millisecond)
	defer ticker.Stop()
	for {
		if err := deadline.Err(); err != nil {
			return err
		}
		if ready() {
			return nil
		}
		select {
		case <-deadline.Done():
			return deadline.Err()
		case <-ticker.C:
		}
	}
}

func TestSyncwaveCapacityGraphStopsOnAbort(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	checks := 0
	err := waitCapacityGraph(ctx, func() bool {
		checks++
		cancel()
		return false
	})
	require.ErrorIs(t, err, context.Canceled)
	require.Equal(t, 1, checks)
}

func verifyRoomSources(t *testing.T, window context.Context, profile mediaProfile, sources mediaSources, grant roomGrant, room, seconds int, joinSlots, publishSlots chan struct{}, startPublishing, startWindow func()) {
	t.Helper()
	seats, cameras := profile.seats, profile.cameras
	sharingSeat := -1
	if profile.share {
		sharingSeat = cameras
	}
	require.Equal(t, seats, len(grant.Tokens))
	peers := make([]*capacityPeer, seats)
	clients := make([]*testclient.RTCClient, seats)
	receivers := make([]*mediaReceiver, seats)
	joinErrs := capacitySeatOperations(window, seats, grant.SeatJoinParallel, joinSlots, func(i int) error {
		receivers[i] = &mediaReceiver{ssrc: make(map[uint32]mediaCounters)}
		peer, err := openCapacityPeer(window, room, i, grant.Port, grant.Tokens[i], receivers[i].observe)
		peers[i] = peer
		if err == nil && grant.SeatJoinParallel > 1 {
			// Keep the same slot until ICE/DTLS is ready, so a burst of successful
			// WebSocket upgrades cannot create an unbounded transport backlog.
			return waitForCapacityTransport(peer.client, room, i)
		}
		return err
	})
	for i, peer := range peers {
		if peer != nil {
			clients[i] = peer.client
		}
	}
	var retirement *soakRetirementEvidence
	t.Cleanup(func() {
		leaveAcks := 0
		if grant.GracefulLeave {
			leaveAcks = waitCapacityLeaves(room, peers)
		}
		for i := len(clients) - 1; i >= 0; i-- {
			if client := clients[i]; client != nil {
				client.Stop()
			}
		}
		if retirement != nil {
			retirement.ClosedAt = time.Now().UTC()
			retirement.LeaveAcks = leaveAcks
			if leaveAcks != seats {
				t.Errorf("retired room %d acknowledged %d of %d leaves", room, leaveAcks, seats)
			}
			data, err := json.Marshal(retirement)
			require.NoError(t, err)
			fmt.Printf("SYNCWAVE_RTC_SOAK_RETIRED %s\n", data)
		}
	})
	for i, err := range joinErrs {
		require.NoErrorf(t, err, "room %d seat %d failed to join", room, i)
	}
	if grant.SeatJoinParallel <= 1 {
		transportErrs := capacitySeatOperations(window, seats, seats, nil, func(i int) error {
			return waitForCapacityTransport(clients[i], room, i)
		})
		for _, err := range transportErrs {
			require.NoError(t, err)
		}
	}
	if startPublishing != nil {
		fmt.Printf("SYNCWAVE_RTC_ROOM_TRANSPORT_READY room=%d seats=%d\n", room, seats)
		startPublishing()
		if grant.PublishDelayMs > 0 {
			timer := time.NewTimer(time.Duration(grant.PublishDelayMs) * time.Millisecond)
			defer timer.Stop()
			select {
			case <-timer.C:
			case <-window.Done():
				t.Fatal("observation canceled while waiting for scheduled room publication")
			}
		}
		fmt.Printf("SYNCWAVE_RTC_ROOM_PUBLISH_BEGIN room=%d delay_ms=%d utc=%s\n",
			room, grant.PublishDelayMs, time.Now().UTC().Format(time.RFC3339Nano))
	}
	ctx, stop := context.WithCancel(window)
	t.Cleanup(stop)
	writeErrors := make(chan error, seats+cameras+1)
	perClock := 0
	if grant.RoomSourceClock {
		perClock = grant.SourceClockSeats
		if perClock == 0 {
			perClock = seats
		}
		require.Positive(t, perClock)
	}
	voicePhaseRoom := -1
	if grant.StaggerVoiceClocks {
		require.Positive(t, perClock)
		voicePhaseRoom = room
	}
	voiceClocks := roomSourceClocks(ctx, sources.voice, seats, perClock, voicePhaseRoom, writeErrors)
	cameraClocks := roomSourceClocks(ctx, sources.camera, cameras, perClock, -1, writeErrors)
	var screenClock *mediaLoadClock
	if profile.share && perClock > 0 {
		screenClock = newRoomSourceClock(ctx, sources.share, 1, -1, writeErrors)
	}
	type seatTracks struct {
		voice  *mediaLoadWriter
		camera *mediaLoadWriter
		screen *mediaLoadWriter
	}
	published := make([]seatTracks, seats)
	publishStarted := time.Now()
	publishErrs := capacitySeatOperations(ctx, seats, grant.SeatPublishParallel, publishSlots, func(i int) error {
		var err error
		tracks := &published[i]
		peer := peers[i].quotaPeer
		tracks.voice, err = publishLoadSource(ctx, peer, livekit.TrackSource_MICROPHONE, fmt.Sprintf("voice-%d", i), sources.voice, voiceClocks[i], writeErrors, grant.FixedOpusRTP)
		if err != nil {
			return err
		}
		if i < cameras {
			tracks.camera, err = publishLoadSource(ctx, peer, livekit.TrackSource_CAMERA, fmt.Sprintf("camera-%d", i), sources.camera, cameraClocks[i], writeErrors, false)
			if err != nil {
				return err
			}
		}
		if i == sharingSeat {
			tracks.screen, err = publishLoadSource(ctx, peer, livekit.TrackSource_SCREEN_SHARE, "screen", sources.share, screenClock, writeErrors, false)
		}
		return err
	})
	publishFailures := 0
	for i, err := range publishErrs {
		if err != nil {
			publishFailures++
			fmt.Printf("SYNCWAVE_RTC_PUBLISH_FAILED room=%d seat=%d error=%v\n", room, i, err)
		}
	}
	fmt.Printf("SYNCWAVE_RTC_ROOM_PUBLICATION room=%d seats=%d failed_seats=%d elapsed_ms=%d\n",
		room, seats, publishFailures, time.Since(publishStarted).Milliseconds())
	require.Zero(t, publishFailures, "capacity publication was not established")
	writers := make(map[publisherSource]*mediaLoadWriter, seats+cameras+1)
	for i, tracks := range published {
		owner := clients[i].ID()
		writers[publisherSource{owner, "voice"}] = tracks.voice
		if tracks.camera != nil {
			writers[publisherSource{owner, "camera"}] = tracks.camera
		}
		if tracks.screen != nil {
			writers[publisherSource{owner, "screen"}] = tracks.screen
		}
	}

	expectedTracks := func(i int) int {
		count := seats - 1 + cameras
		if profile.share && i != sharingSeat {
			count++
		}
		if i < cameras {
			count--
		}
		return count
	}
	if err := waitCapacityGraph(ctx, func() bool {
		for i, client := range clients {
			tracks := 0
			for _, items := range client.SubscribedTracks() {
				tracks += len(items)
			}
			if tracks != expectedTracks(i) || client.BytesReceived() == 0 {
				return false
			}
		}
		return true
	}); err != nil {
		if ctx.Err() != nil {
			fmt.Printf("SYNCWAVE_RTC_GRAPH_CANCELED room=%d\n", room)
			t.Fatal("capacity preparation was canceled before the subscription graph was ready")
		}
		for seat, client := range clients {
			var audio, video, withoutRTP int
			subscribed := client.SubscribedTracks()
			for _, items := range subscribed {
				for _, track := range items {
					switch track.Kind() {
					case webrtc.RTPCodecTypeAudio:
						audio++
					case webrtc.RTPCodecTypeVideo:
						video++
					}
					if receivers[seat].counts(track.SSRC()).packets == 0 {
						withoutRTP++
					}
				}
			}
			readinessBytes := client.BytesReceived()
			if audio+video != expectedTracks(seat) || readinessBytes == 0 {
				fmt.Printf("SYNCWAVE_RTC_GRAPH_TIMEOUT room=%d seat=%d expected_audio=%d actual_audio=%d expected_video=%d actual_video=%d without_rtp=%d readiness_bytes=%d\n",
					room, seat, seats-1, audio, expectedTracks(seat)-(seats-1), video, withoutRTP, readinessBytes)
			}
			if audio < seats-1 {
				for sourceSeat, publisher := range clients {
					if sourceSeat == seat {
						continue
					}
					found := false
					for _, track := range subscribed[publisher.ID()] {
						found = found || track.Kind() == webrtc.RTPCodecTypeAudio
					}
					if !found {
						fmt.Printf("SYNCWAVE_RTC_GRAPH_MISSING_AUDIO room=%d seat=%d source_seat=%d writes=%d\n",
							room, seat, sourceSeat, published[sourceSeat].voice.samples.Load())
					}
				}
			}
		}
		t.Fatal("the full subscription graph did not receive media")
	}
	assertMediaRoute := func(phase string) {
		if grant.MediaIP == "" {
			return
		}
		for seat, client := range clients {
			require.Truef(t, client.SyncwaveCapacityUDPRouteFixture(grant.MediaIP, grant.MediaUDPRange),
				"seat %d must select the configured SFU host UDP path in both directions", seat)
		}
		if grant.MediaUDPRange[0] != 0 {
			fmt.Printf("SYNCWAVE_RTC_DEDICATED_ICE_ROUTE phase=%s room=%d seats=%d first=%d last=%d\n",
				phase, room, seats, grant.MediaUDPRange[0], grant.MediaUDPRange[1])
		}
	}
	assertMediaRoute("before")
	if grant.FixedOpusRTP {
		fmt.Printf("SYNCWAVE_RTC_FIXED_OPUS_RTP room=%d tracks=%d\n", room, seats)
	}
	if grant.StaggerVoiceClocks {
		phases := []int64{}
		for start := 0; start < seats; start += perClock {
			phases = append(phases, voiceClocks[start].phase.Nanoseconds())
		}
		fmt.Printf("SYNCWAVE_RTC_VOICE_CLOCK_PHASES room=%d phases_ns=%v\n", room, phases)
	}
	fmt.Printf("SYNCWAVE_RTC_ROOM_READY room=%d seats=%d port=%d\n", room, seats, grant.Port)
	if startWindow != nil {
		startWindow()
	}

	previous := make([]map[webrtc.SSRC]mediaCounters, seats)
	priorWrites := make(map[publisherSource]uint64, len(writers))
	clockKinds := make(map[*mediaLoadClock]string)
	clockBefore := make(map[*mediaLoadClock]mediaLoadClockCounts)
	for publisher, writer := range writers {
		priorWrites[publisher] = writer.samples.Load()
		if _, known := clockKinds[writer.clock]; !known {
			clockKinds[writer.clock] = publisher.kind
			clockBefore[writer.clock] = writer.clock.counts()
		}
	}
	for i, client := range clients {
		previous[i] = make(map[webrtc.SSRC]mediaCounters)
		for _, tracks := range client.SubscribedTracks() {
			for _, track := range tracks {
				previous[i][track.SSRC()] = receivers[i].counts(track.SSRC())
			}
		}
	}
	var screenPublisher livekit.ParticipantID
	if profile.share {
		screenPublisher = clients[sharingSeat].ID()
	}
	if grant.SoakSampleSeconds == 0 {
		deadline := time.NewTimer(time.Duration(seconds) * time.Second)
		defer deadline.Stop()
		select {
		case <-deadline.C:
		case <-window.Done():
			t.Fatal("capacity controller disconnected before the observation ended")
		}
	} else {
		retirement = observeRoomSoak(t, window, profile, room, seconds, grant.SoakSampleSeconds, grant.MediaIP, grant.MediaUDPRange,
			clients, receivers, writers, previous, priorWrites, screenPublisher, expectedTracks, writeErrors)
	}
	stop()
	if retirement != nil {
		return
	}
	assertMediaRoute("after")
	inputSamples := make(map[publisherSource]uint64, len(writers))
	for publisher, writer := range writers {
		inputSamples[publisher] = writer.samples.Load() - priorWrites[publisher]
	}
	type clockSummary struct {
		clocks int
		mediaLoadClockCounts
	}
	summaries := make(map[string]clockSummary)
	for clock, kind := range clockKinds {
		summary := summaries[kind]
		before, after := clockBefore[clock], clock.counts()
		summary.clocks++
		summary.ticks += after.ticks - before.ticks
		summary.missed += after.missed - before.missed
		summary.wakeNS += after.wakeNS - before.wakeNS
		summary.writeNS += after.writeNS - before.writeNS
		summaries[kind] = summary
	}
	for kind, summary := range summaries {
		fmt.Printf("SYNCWAVE_RTC_SOURCE_CLOCK room=%d kind=%s clocks=%d ticks=%d missed=%d wake_us=%d write_us=%d\n",
			room, kind, summary.clocks, summary.ticks, summary.missed, summary.wakeNS/1000, summary.writeNS/1000)
	}
	select {
	case err := <-writeErrors:
		require.NoError(t, err)
	default:
	}
	total, minVoice, minCamera, minShare := 0, 1<<30, 1<<30, 1<<30
	voices, videos, shares := 0, 0, 0
	for i, client := range clients {
		tracks := 0
		for publisher, items := range client.SubscribedTracks() {
			for _, track := range items {
				tracks++
				ssrc := track.SSRC()
				start, existed := previous[i][ssrc]
				require.True(t, existed, "a subscriber transport replaced a track during the observation")
				counts := receivers[i].counts(ssrc)
				delta := counts.packets - start.packets
				markers := counts.frames - start.frames
				total += delta
				kind := "camera"
				if track.Kind() == webrtc.RTPCodecTypeAudio {
					kind = "voice"
					voices++
					minVoice = min(minVoice, delta)
				} else if publisher == screenPublisher {
					kind = "screen"
					shares++
					minShare = min(minShare, markers)
				} else {
					videos++
					minCamera = min(minCamera, markers)
				}
				source := publisherSource{publisher, kind}
				fmt.Printf("SYNCWAVE_RTC_SUBSCRIPTION room=%d subscriber=%d kind=%s ssrc=%d packets=%d markers=%d payload_bytes=%d input_samples=%d\n",
					room, i, kind, ssrc, delta, markers, counts.bytes-start.bytes, inputSamples[source])
			}
		}
		require.Equal(t, expectedTracks(i), tracks)
	}
	require.Equal(t, seats*(seats-1), voices)
	require.Equal(t, cameras*(seats-1), videos)
	require.GreaterOrEqual(t, minVoice, seconds*100/3)
	if cameras > 0 {
		require.GreaterOrEqual(t, minCamera, seconds*40/3)
	} else {
		minCamera = 0
	}
	if profile.share {
		require.Equal(t, seats-1, shares)
		require.GreaterOrEqual(t, minShare, seconds*6)
	} else {
		require.Zero(t, shares)
		minShare = 0
	}
	fmt.Printf("SYNCWAVE_RTC_FULL_ROOM room=%d seats=%d cameras=%d screen=%t window_s=%d rtp_packets=%d min_voice_packets=%d min_camera_markers=%d min_screen_markers=%d media_ip=%s\n",
		room, seats, cameras, profile.share, seconds, total, minVoice, minCamera, minShare, grant.MediaIP)
}
