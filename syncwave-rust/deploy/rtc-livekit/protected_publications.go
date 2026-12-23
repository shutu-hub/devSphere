// Compiled into the pinned LiveKit SFU by the protected candidate overlay.
package sfu

import (
	"time"

	"github.com/livekit/protocol/livekit"
)

const syncwavePublishNegotiation = 10 * time.Second

type syncwavePublishRoom struct {
	call       string
	generation int64
}

type syncwavePublication struct {
	owner        livekit.ParticipantID
	source       livekit.TrackSource
	pendingUntil time.Time
}

type syncwavePublications map[syncwavePublishRoom]map[livekit.TrackID]syncwavePublication

func SyncwaveLimitedVideoSource(source livekit.TrackSource) bool {
	return source == livekit.TrackSource_CAMERA || source == livekit.TrackSource_SCREEN_SHARE
}

func publicationRoom(scope P0LeaseCheck) syncwavePublishRoom {
	return syncwavePublishRoom{call: scope.CallID, generation: scope.RoomGeneration}
}

// The node mutex protects all mutations. A room has at most nine entries, so
// finding a free slot only examines that room's small publication set.
func (slots syncwavePublications) reserve(room syncwavePublishRoom, owner livekit.ParticipantID, track livekit.TrackID, source livekit.TrackSource, now time.Time) bool {
	if track == "" {
		return false
	}
	tracks := slots[room]
	if tracks == nil {
		tracks = make(map[livekit.TrackID]syncwavePublication)
		slots[room] = tracks
	}
	for id, existing := range tracks {
		if !existing.pendingUntil.IsZero() && !now.Before(existing.pendingUntil) {
			delete(tracks, id)
		}
	}
	count := 0
	for id, existing := range tracks {
		if id == track || (existing.owner == owner && existing.source == source) {
			return false
		}
		if existing.source == source {
			count++
		}
	}
	limit := 1
	if source == livekit.TrackSource_CAMERA {
		limit = 8
	}
	if count >= limit {
		return false
	}
	tracks[track] = syncwavePublication{owner: owner, source: source, pendingUntil: now.Add(syncwavePublishNegotiation)}
	return true
}

func (slots syncwavePublications) activate(room syncwavePublishRoom, owner livekit.ParticipantID, track livekit.TrackID, source livekit.TrackSource, now time.Time) bool {
	entry, exists := slots[room][track]
	if !exists || entry.owner != owner || entry.source != source || entry.pendingUntil.IsZero() {
		return false
	}
	if !now.Before(entry.pendingUntil) {
		slots.release(room, owner, track)
		return false
	}
	entry.pendingUntil = time.Time{}
	slots[room][track] = entry
	return true
}

func (slots syncwavePublications) release(room syncwavePublishRoom, owner livekit.ParticipantID, track livekit.TrackID) {
	tracks := slots[room]
	if current, found := tracks[track]; found && current.owner == owner {
		delete(tracks, track)
	}
	if len(tracks) == 0 {
		delete(slots, room)
	}
}

func (slots syncwavePublications) closeSession(room syncwavePublishRoom, owner livekit.ParticipantID) {
	tracks := slots[room]
	for track, current := range tracks {
		if current.owner == owner {
			delete(tracks, track)
		}
	}
	if len(tracks) == 0 {
		delete(slots, room)
	}
}

func ReserveSyncwavePublication(owner livekit.ParticipantID, track livekit.TrackID, source livekit.TrackSource) bool {
	if !SyncwaveLimitedVideoSource(source) {
		return true
	}
	node := syncwaveRTC.Load()
	if node == nil {
		return false
	}
	node.mu.Lock()
	defer node.mu.Unlock()
	session, exists := node.byID[owner]
	now := time.Now()
	return exists && session.lease.activeAt(now) && node.publications.reserve(publicationRoom(session.scope), owner, track, source, now)
}

func ActivateSyncwavePublication(owner livekit.ParticipantID, track livekit.TrackID, source livekit.TrackSource) bool {
	if !SyncwaveLimitedVideoSource(source) {
		return true
	}
	node := syncwaveRTC.Load()
	if node == nil {
		return false
	}
	node.mu.Lock()
	defer node.mu.Unlock()
	session, exists := node.byID[owner]
	now := time.Now()
	return exists && session.lease.activeAt(now) && node.publications.activate(publicationRoom(session.scope), owner, track, source, now)
}

func ReleaseSyncwavePublication(owner livekit.ParticipantID, track livekit.TrackID) {
	node := syncwaveRTC.Load()
	if node == nil {
		return
	}
	node.mu.Lock()
	defer node.mu.Unlock()
	if session, exists := node.byID[owner]; exists {
		node.publications.release(publicationRoom(session.scope), owner, track)
	}
}
