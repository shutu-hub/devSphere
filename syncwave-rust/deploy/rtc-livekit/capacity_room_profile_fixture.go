package service

import (
	"context"
	"encoding/json"
	"os"
	"sync/atomic"
	"time"
)

var syncwaveFixtureRooms struct {
	enabled          atomic.Bool
	sweepsStarted    atomic.Uint64
	sweepsCompleted  atomic.Uint64
	lastSweepStartMS atomic.Int64
	maxSweepUS       atomic.Uint64
	callbackStarted  atomic.Uint64
	rpcClosed        atomic.Uint64
	metricEnded      atomic.Uint64
	stateDeleted     atomic.Uint64
}

func beginSyncwaveFixtureRoomSweep() func() {
	if !syncwaveFixtureRooms.enabled.Load() {
		return func() {}
	}
	started := time.Now()
	syncwaveFixtureRooms.lastSweepStartMS.Store(started.UnixMilli())
	syncwaveFixtureRooms.sweepsStarted.Add(1)
	return func() {
		elapsed := uint64(time.Since(started).Microseconds())
		for max := syncwaveFixtureRooms.maxSweepUS.Load(); elapsed > max; max = syncwaveFixtureRooms.maxSweepUS.Load() {
			if syncwaveFixtureRooms.maxSweepUS.CompareAndSwap(max, elapsed) {
				break
			}
		}
		syncwaveFixtureRooms.sweepsCompleted.Add(1)
	}
}

type syncwaveFixtureRoomSnapshot struct {
	UTC              time.Time      `json:"utc"`
	States           map[string]int `json:"states"`
	SweepsStarted    uint64         `json:"sweeps_started"`
	SweepsCompleted  uint64         `json:"sweeps_completed"`
	LastSweepStartMS int64          `json:"last_sweep_start_ms"`
	MaxSweepUS       uint64         `json:"max_sweep_us"`
	CallbackStarted  uint64         `json:"callback_started"`
	RPCClosed        uint64         `json:"rpc_closed"`
	MetricEnded      uint64         `json:"metric_ended"`
	StateDeleted     uint64         `json:"state_deleted"`
}

func (r *RoomManager) snapshotSyncwaveFixtureRooms() syncwaveFixtureRoomSnapshot {
	now := time.Now()
	states := make(map[string]int)
	if r.lock.TryRLock() {
		for _, room := range r.rooms {
			states[room.SyncwaveFixtureIdleState(now.Unix())]++
		}
		r.lock.RUnlock()
	} else {
		states["manager_lock_busy"]++
	}
	return syncwaveFixtureRoomSnapshot{
		UTC: now.UTC(), States: states,
		SweepsStarted: syncwaveFixtureRooms.sweepsStarted.Load(), SweepsCompleted: syncwaveFixtureRooms.sweepsCompleted.Load(),
		LastSweepStartMS: syncwaveFixtureRooms.lastSweepStartMS.Load(), MaxSweepUS: syncwaveFixtureRooms.maxSweepUS.Load(),
		CallbackStarted: syncwaveFixtureRooms.callbackStarted.Load(), RPCClosed: syncwaveFixtureRooms.rpcClosed.Load(),
		MetricEnded: syncwaveFixtureRooms.metricEnded.Load(), StateDeleted: syncwaveFixtureRooms.stateDeleted.Load(),
	}
}

// StartSyncwaveRoomFixture is only compiled into the local capacity diagnostic.
func (s *LivekitServer) StartSyncwaveRoomFixture(ctx context.Context) (func(), error) {
	name := os.Getenv("SYNCWAVE_RTC_FIXTURE_PROFILE_NAME")
	if name == "" {
		return func() {}, nil
	}
	output, err := os.Create(name + ".rooms.jsonl")
	if err != nil {
		return nil, err
	}
	syncwaveFixtureRooms.enabled.Store(true)
	ctx, cancel := context.WithCancel(ctx)
	done := make(chan struct{})
	go func() {
		defer close(done)
		defer output.Close()
		ticker := time.NewTicker(500 * time.Millisecond)
		defer ticker.Stop()
		encoder := json.NewEncoder(output)
		for {
			if encoder.Encode(s.roomManager.snapshotSyncwaveFixtureRooms()) != nil {
				return
			}
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
			}
		}
	}()
	return func() {
		cancel()
		<-done
	}, nil
}
