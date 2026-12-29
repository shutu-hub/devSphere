// Fixture helper in LiveKit's pinned test client package. SDP is negotiated
// with the real node after removing the sender, as with JS SDK unpublish.
package client

import (
	"errors"

	"github.com/livekit/livekit-server/pkg/rtc/types"
	"github.com/pion/webrtc/v4"
)

func (c *RTCClient) SyncwaveUnpublishFixture(sid string) error {
	c.lock.Lock()
	sender := c.trackSenders[sid]
	if sender == nil {
		c.lock.Unlock()
		return errors.New("missing fixture sender")
	}
	err := c.publisher.RemoveTrack(sender)
	if err == nil {
		delete(c.trackSenders, sid)
		delete(c.localTracks, sid)
	}
	c.lock.Unlock()
	if err != nil {
		return err
	}
	c.publisher.Negotiate(false)
	return nil
}

func (c *RTCClient) SyncwaveCapacityUDPRouteFixture(remoteIP string, ports [2]uint16) bool {
	transports := []*types.ICEConnectionInfo{c.publisher.GetICEConnectionInfo()}
	if c.subscriber != nil {
		transports = append(transports, c.subscriber.GetICEConnectionInfo())
	}
	for _, transport := range transports {
		if transport.Type != types.ICEConnectionTypeUDP {
			return false
		}
		var selected *types.ICECandidateExtended
		for _, remote := range transport.Remote {
			if remote.SelectedOrder > 0 && (selected == nil || remote.SelectedOrder > selected.SelectedOrder) {
				selected = remote
			}
		}
		if selected == nil || selected.Candidate == nil ||
			selected.Candidate.Typ != webrtc.ICECandidateTypeHost ||
			selected.Candidate.Protocol != webrtc.ICEProtocolUDP ||
			selected.Candidate.Address != remoteIP {
			return false
		}
		if ports != [2]uint16{} && (selected.Candidate.Port < ports[0] || selected.Candidate.Port > ports[1]) {
			return false
		}
	}
	return true
}
