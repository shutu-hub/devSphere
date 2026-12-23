package sfu

import (
	"sync"
	"sync/atomic"
	"time"
)

type MediaLease struct {
	deadline atomic.Pointer[time.Time]
	mu       sync.Mutex
	revision uint64
	closed   bool
}

func (lease *MediaLease) activeAt(now time.Time) bool {
	if lease == nil {
		return false
	}
	deadline := lease.deadline.Load()
	return deadline != nil && now.Before(*deadline)
}

func (lease *MediaLease) beginRenewal() uint64 {
	lease.mu.Lock()
	defer lease.mu.Unlock()
	lease.revision++
	return lease.revision
}

func (lease *MediaLease) settleRenewal(revision uint64, deadline *time.Time) {
	lease.mu.Lock()
	defer lease.mu.Unlock()
	if !lease.closed && lease.revision == revision {
		lease.deadline.Store(deadline)
	}
}

func (lease *MediaLease) close() {
	lease.mu.Lock()
	defer lease.mu.Unlock()
	lease.closed = true
	lease.deadline.Store(nil)
}
