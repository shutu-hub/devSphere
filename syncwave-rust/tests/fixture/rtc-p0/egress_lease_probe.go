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
	deadline time.Time
	dropped  atomic.Uint64
}

var p0TrackLeases sync.Map
var p0SubscriberLeases sync.Map

func P0SetTrackLease(id livekit.TrackID, deadline time.Time) (*P0EgressLease, func()) {
	lease := &P0EgressLease{deadline: deadline}
	p0TrackLeases.Store(id, lease)
	return lease, func() { p0TrackLeases.CompareAndDelete(id, lease) }
}

func P0SetSubscriberLease(id livekit.ParticipantID, deadline time.Time) (*P0EgressLease, func()) {
	lease := &P0EgressLease{deadline: deadline}
	p0SubscriberLeases.Store(id, lease)
	return lease, func() { p0SubscriberLeases.CompareAndDelete(id, lease) }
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
		if !time.Now().Before(lease.deadline) {
			lease.dropped.Add(1)
			return false
		}
	}
	if value, ok := p0SubscriberLeases.Load(writer.subscriber); ok {
		lease := value.(*P0EgressLease)
		if !time.Now().Before(lease.deadline) {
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
