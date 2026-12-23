// This file is injected into the upstream SFU only by the P0 overlay.
package sfu

import (
	"sync"
	"sync/atomic"
	"time"

	"github.com/pion/rtp"
	"github.com/pion/webrtc/v4"

	"github.com/livekit/protocol/livekit"
)

type P0EgressLease struct {
	MediaLease
	dropped atomic.Uint64
}

var p0TrackLeases sync.Map
var p0SubscriberLeases sync.Map

func P0SetTrackLease(id livekit.TrackID, deadline time.Time) (*P0EgressLease, func()) {
	lease := &P0EgressLease{}
	lease.deadline.Store(&deadline)
	return lease, P0BindTrackLease(id, lease)
}

func P0BindTrackLease(id livekit.TrackID, lease *P0EgressLease) func() {
	p0TrackLeases.Store(id, lease)
	return func() { p0TrackLeases.CompareAndDelete(id, lease) }
}

func P0SetSubscriberLease(id livekit.ParticipantID, deadline time.Time) (*P0EgressLease, func()) {
	lease := &P0EgressLease{}
	lease.deadline.Store(&deadline)
	return lease, P0BindSubscriberLease(id, lease)
}

func P0BindSubscriberLease(id livekit.ParticipantID, lease *P0EgressLease) func() {
	p0SubscriberLeases.Store(id, lease)
	return func() { p0SubscriberLeases.CompareAndDelete(id, lease) }
}

func (lease *P0EgressLease) Dropped() uint64 { return lease.dropped.Load() }

type p0LeaseWriter struct {
	downstream webrtc.TrackLocalWriter
	track      livekit.TrackID
	subscriber livekit.ParticipantID
}

func p0WrapWriter(writer webrtc.TrackLocalWriter, track livekit.TrackID, subscriber livekit.ParticipantID) webrtc.TrackLocalWriter {
	return &p0LeaseWriter{downstream: writer, track: track, subscriber: subscriber}
}

func (writer *p0LeaseWriter) permitted() bool {
	if value, ok := p0TrackLeases.Load(writer.track); ok {
		lease := value.(*P0EgressLease)
		if !lease.activeAt(time.Now()) {
			lease.dropped.Add(1)
			return false
		}
	}
	if value, ok := p0SubscriberLeases.Load(writer.subscriber); ok {
		lease := value.(*P0EgressLease)
		if !lease.activeAt(time.Now()) {
			lease.dropped.Add(1)
			return false
		}
	}
	return true
}

func (writer *p0LeaseWriter) WriteRTP(header *rtp.Header, payload []byte) (int, error) {
	if !writer.permitted() {
		return 0, nil
	}
	return writer.downstream.WriteRTP(header, payload)
}

func (writer *p0LeaseWriter) Write(packet []byte) (int, error) {
	if !writer.permitted() {
		return 0, nil
	}
	return writer.downstream.Write(packet)
}
