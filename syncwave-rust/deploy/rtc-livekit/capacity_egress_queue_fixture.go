// Compiled only into the isolated native capacity diagnostic.
package pacer

import (
	"sync"
	"sync/atomic"
	"time"

	"github.com/livekit/protocol/logger"
	"github.com/livekit/protocol/utils/mono"
)

const syncwaveFixtureQueueCapacity = 64
const syncwaveFixtureQueueMaxAge = 40 * time.Millisecond

type syncwaveFixtureQueuedPacket struct {
	packet   *Packet
	queuedAt int64
}

type syncwaveFixtureEgressQueue struct {
	*Base
	mu      sync.Mutex
	stopped atomic.Bool
	packets chan syncwaveFixtureQueuedPacket
}

var syncwaveFixtureEgress struct {
	accepted atomic.Uint64
	full     atomic.Uint64
	expired  atomic.Uint64
	closed   atomic.Uint64
	sent     atomic.Uint64
	waitUS   atomic.Uint64
}

type SyncwaveFixtureEgressCounts struct {
	Accepted uint64 `json:"accepted"`
	Full     uint64 `json:"full_drops"`
	Expired  uint64 `json:"expired_drops"`
	Closed   uint64 `json:"closed_drops"`
	Sent     uint64 `json:"dispatched"`
	WaitUS   uint64 `json:"dispatch_wait_us"`
}

func SyncwaveFixtureEgressSnapshot() SyncwaveFixtureEgressCounts {
	return SyncwaveFixtureEgressCounts{
		Accepted: syncwaveFixtureEgress.accepted.Load(),
		Full:     syncwaveFixtureEgress.full.Load(),
		Expired:  syncwaveFixtureEgress.expired.Load(),
		Closed:   syncwaveFixtureEgress.closed.Load(),
		Sent:     syncwaveFixtureEgress.sent.Load(),
		WaitUS:   syncwaveFixtureEgress.waitUS.Load(),
	}
}

func NewSyncwaveFixtureEgress(log logger.Logger) Pacer {
	q := &syncwaveFixtureEgressQueue{
		Base:    NewBase(log, nil),
		packets: make(chan syncwaveFixtureQueuedPacket, syncwaveFixtureQueueCapacity),
	}
	go q.run()
	return q
}

func (q *syncwaveFixtureEgressQueue) Stop() {
	q.mu.Lock()
	defer q.mu.Unlock()
	if !q.stopped.Swap(true) {
		close(q.packets)
	}
}

func (q *syncwaveFixtureEgressQueue) Enqueue(packet *Packet) {
	q.mu.Lock()
	if q.stopped.Load() {
		q.mu.Unlock()
		syncwaveFixtureEgress.closed.Add(1)
		releaseSyncwaveFixturePacket(packet)
		return
	}
	select {
	case q.packets <- syncwaveFixtureQueuedPacket{packet: packet, queuedAt: mono.UnixNano()}:
		q.mu.Unlock()
		syncwaveFixtureEgress.accepted.Add(1)
	default:
		q.mu.Unlock()
		syncwaveFixtureEgress.full.Add(1)
		releaseSyncwaveFixturePacket(packet)
	}
}

func (q *syncwaveFixtureEgressQueue) run() {
	for entry := range q.packets {
		wait := time.Duration(mono.UnixNano() - entry.queuedAt)
		switch {
		case q.stopped.Load():
			syncwaveFixtureEgress.closed.Add(1)
			releaseSyncwaveFixturePacket(entry.packet)
		case wait > syncwaveFixtureQueueMaxAge:
			syncwaveFixtureEgress.expired.Add(1)
			releaseSyncwaveFixturePacket(entry.packet)
		default:
			syncwaveFixtureEgress.sent.Add(1)
			syncwaveFixtureEgress.waitUS.Add(uint64(max(wait.Microseconds(), 0)))
			// SendPacket still invokes the protected writer at dispatch, including repair packets.
			q.SendPacket(entry.packet)
		}
	}
}
