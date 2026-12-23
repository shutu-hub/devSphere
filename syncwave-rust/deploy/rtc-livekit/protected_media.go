// Compiled into the pinned LiveKit SFU by the protected candidate overlay.
package sfu

import (
	"context"
	"errors"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/pion/rtp"
	"github.com/pion/webrtc/v4"

	"github.com/livekit/protocol/livekit"
)

const syncwaveRenewalInterval = 250 * time.Millisecond
const syncwaveRenewalBatch = 100
const syncwaveRenewalShards = 4

var syncwaveRTC atomic.Pointer[syncwaveRTCAuthority]
var errSyncwaveLeaseDenied = errors.New("RTC media lease denied")
var errSyncwaveAuthorityUnavailable = errors.New("RTC media authority unavailable")

type syncwaveMediaSession struct {
	scope        P0LeaseCheck
	lease        *MediaLease
	renewalShard int
}

type syncwaveRTCAuthority struct {
	client       *P0LeaseAuthority
	mu           sync.RWMutex
	byID         map[livekit.ParticipantID]syncwaveMediaSession
	byScope      map[P0LeaseCheck]livekit.ParticipantID
	publications syncwavePublications
}

func ConfigureSyncwaveRTC(ctx context.Context, url, token string) (func(), error) {
	if len(token) < 32 || len(token) > 256 || strings.ContainsAny(token, " \r\n\t") {
		return nil, errSyncwaveAuthorityUnavailable
	}
	client, err := P0NewLeaseAuthority(url, token)
	if err != nil {
		return nil, err
	}
	node := &syncwaveRTCAuthority{
		client:       client,
		byID:         make(map[livekit.ParticipantID]syncwaveMediaSession),
		byScope:      make(map[P0LeaseCheck]livekit.ParticipantID),
		publications: make(syncwavePublications),
	}
	if !syncwaveRTC.CompareAndSwap(nil, node) {
		client.Close()
		return nil, errors.New("RTC media authority is already configured")
	}
	ctx, cancel := context.WithCancel(ctx)
	var renewals sync.WaitGroup
	for shard := range syncwaveRenewalShards {
		renewals.Go(func() {
			node.renewLoop(ctx, shard)
		})
	}
	return func() {
		syncwaveRTC.CompareAndSwap(node, nil)
		cancel()
		renewals.Wait()
		node.mu.Lock()
		for _, session := range node.byID {
			session.lease.close()
		}
		clear(node.byID)
		clear(node.byScope)
		clear(node.publications)
		node.mu.Unlock()
		node.client.Close()
	}, nil
}

func CheckSyncwaveRTCAdmission(ctx context.Context, room, identity string) (bool, error) {
	node := syncwaveRTC.Load()
	if node == nil {
		return false, errSyncwaveAuthorityUnavailable
	}
	scope, valid := P0ParseLeaseScope(room, identity)
	if !valid {
		return false, nil
	}
	return node.client.Admit(ctx, scope)
}

func StartSyncwaveRTCSession(ctx context.Context, id livekit.ParticipantID, room, identity string) error {
	node := syncwaveRTC.Load()
	if node == nil {
		return errSyncwaveAuthorityUnavailable
	}
	scope, valid := P0ParseLeaseScope(room, identity)
	if !valid {
		return errSyncwaveLeaseDenied
	}
	lease := &MediaLease{}
	if err := node.refresh(ctx, scope, lease); err != nil {
		return err
	}
	node.mu.Lock()
	defer node.mu.Unlock()
	if syncwaveRTC.Load() != node {
		lease.close()
		return errSyncwaveAuthorityUnavailable
	}
	if oldID, found := node.byScope[scope]; found {
		old := node.byID[oldID]
		old.lease.close()
		node.publications.closeSession(publicationRoom(old.scope), oldID)
		delete(node.byID, oldID)
	}
	node.byID[id] = syncwaveMediaSession{scope: scope, lease: lease, renewalShard: syncwaveSessionShard(id)}
	node.byScope[scope] = id
	return nil
}

func ResumeSyncwaveRTCSession(ctx context.Context, id livekit.ParticipantID, room, identity string) error {
	node := syncwaveRTC.Load()
	if node == nil {
		return errSyncwaveAuthorityUnavailable
	}
	scope, valid := P0ParseLeaseScope(room, identity)
	node.mu.RLock()
	session, tracked := node.byID[id]
	node.mu.RUnlock()
	if !tracked || !valid || session.scope != scope {
		return errSyncwaveLeaseDenied
	}
	return node.refresh(ctx, scope, session.lease)
}

func (node *syncwaveRTCAuthority) refresh(ctx context.Context, scope P0LeaseCheck, lease *MediaLease) error {
	if err := node.client.Renew(ctx, []P0LeaseRenewal{{Check: scope, Lease: lease}}); err != nil {
		return errSyncwaveAuthorityUnavailable
	}
	if !lease.activeAt(time.Now()) {
		return errSyncwaveLeaseDenied
	}
	return nil
}

func CloseSyncwaveRTCSession(id livekit.ParticipantID) {
	node := syncwaveRTC.Load()
	if node == nil {
		return
	}
	node.mu.Lock()
	defer node.mu.Unlock()
	if session, found := node.byID[id]; found {
		delete(node.byID, id)
		delete(node.byScope, session.scope)
		session.lease.close()
		node.publications.closeSession(publicationRoom(session.scope), id)
	}
}

func syncwaveSessionShard(id livekit.ParticipantID) int {
	var hash uint32 = 2166136261
	for i := range len(id) {
		hash = (hash ^ uint32(id[i])) * 16777619
	}
	return int(hash % syncwaveRenewalShards)
}

func (node *syncwaveRTCAuthority) renewLoop(ctx context.Context, shard int) {
	// Start the renewal clocks in separate phases. A slow authority batch in
	// one shard leaves the other shards free to renew their current seats.
	if shard != 0 {
		delay := time.NewTimer(syncwaveRenewalInterval * time.Duration(shard) / syncwaveRenewalShards)
		defer delay.Stop()
		select {
		case <-ctx.Done():
			return
		case <-delay.C:
		}
	}
	ticker := time.NewTicker(syncwaveRenewalInterval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			node.renewSessions(ctx, shard)
		}
	}
}

func (node *syncwaveRTCAuthority) renewSessions(ctx context.Context, shard int) {
	node.mu.RLock()
	batch := make([]P0LeaseRenewal, 0, len(node.byID)/syncwaveRenewalShards+1)
	for _, session := range node.byID {
		if session.renewalShard == shard {
			batch = append(batch, P0LeaseRenewal{Check: session.scope, Lease: session.lease})
		}
	}
	node.mu.RUnlock()
	for len(batch) > 0 && ctx.Err() == nil {
		count := min(len(batch), syncwaveRenewalBatch)
		checks := batch[:count]
		batch = batch[count:]
		// Failures leave the prior local deadline in place.
		_ = node.client.Renew(ctx, checks)
	}
}

type syncwaveScopedWriter struct {
	writer     webrtc.TrackLocalWriter
	publisher  *MediaLease
	subscriber *MediaLease
}

func wrapSyncwaveRTCWriter(writer webrtc.TrackLocalWriter, publisher, subscriber livekit.ParticipantID) webrtc.TrackLocalWriter {
	output := &syncwaveScopedWriter{writer: writer}
	if node := syncwaveRTC.Load(); node != nil {
		node.mu.RLock()
		output.publisher = node.byID[publisher].lease
		output.subscriber = node.byID[subscriber].lease
		node.mu.RUnlock()
	}
	return output
}

func (output *syncwaveScopedWriter) WriteRTP(header *rtp.Header, payload []byte) (int, error) {
	now := time.Now()
	if !output.publisher.activeAt(now) || !output.subscriber.activeAt(now) {
		return 0, nil
	}
	return output.writer.WriteRTP(header, payload)
}

func (output *syncwaveScopedWriter) Write(packet []byte) (int, error) {
	now := time.Now()
	if !output.publisher.activeAt(now) || !output.subscriber.activeAt(now) {
		return 0, nil
	}
	return output.writer.Write(packet)
}
