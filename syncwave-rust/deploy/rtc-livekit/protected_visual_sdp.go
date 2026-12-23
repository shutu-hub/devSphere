// Compiled into the pinned LiveKit RTC package by the protected candidate overlay.
package rtc

import (
	"github.com/livekit/livekit-server/pkg/sfu"
	"github.com/livekit/protocol/livekit"
	lksdp "github.com/livekit/protocol/sdp"
	"github.com/pion/webrtc/v4"
)

func (p *ParticipantImpl) syncwaveRetireVisualTracks(answer webrtc.SessionDescription) {
	parsed, err := answer.Unmarshal()
	if err != nil {
		return
	}
	retired := make(map[string]bool)
	for _, media := range parsed.MediaDescriptions {
		mid, hasMID := media.Attribute("mid")
		if media.MediaName.Media != "video" || !hasMID || mid == "" {
			continue
		}
		_, inactive := media.Attribute("inactive")
		_, sendsOnly := media.Attribute("sendonly")
		retired[mid] = media.MediaName.Port.Value == 0 || inactive || sendsOnly
	}
	p.syncwaveRetirePendingVisualTracks(retired)
	for _, track := range p.GetPublishedTracks() {
		if !sfu.SyncwaveLimitedVideoSource(track.Source()) {
			continue
		}
		info := track.ToProto()
		if !retired[info.GetMid()] {
			continue
		}
		allRetired := true
		for _, codec := range info.GetCodecs() {
			if mid := codec.GetMid(); mid != "" && !retired[mid] {
				allRetired = false
				break
			}
		}
		if allRetired && p.GetPublishedTrack(track.ID()) == track {
			p.RemovePublishedTrack(track, false)
			p.pubLogger.Debugw("syncwave visual publication retired", "trackID", track.ID(), "source", track.Source().String())
		}
	}
}

func (p *ParticipantImpl) syncwaveRetirePendingVisualTracks(retired map[string]bool) {
	offer := p.TransportManager.LastPublisherOfferParsed()
	if offer == nil {
		return
	}
	mids := make(map[string]string)
	for _, media := range offer.MediaDescriptions {
		mid, hasMID := media.Attribute("mid")
		if media.MediaName.Media != "video" || !hasMID || mid == "" {
			continue
		}
		if track := lksdp.GetMediaStreamTrack(media); track != "" {
			if _, accepted := retired[mid]; accepted && !retired[mid] {
				mids[track] = mid
			}
		}
	}
	p.pendingTracksLock.Lock()
	defer p.pendingTracksLock.Unlock()
	for cid, pending := range p.pendingTracks {
		if pending.queued || len(pending.trackInfos) != 1 {
			continue
		}
		info := pending.trackInfos[0]
		if !sfu.SyncwaveLimitedVideoSource(info.GetSource()) {
			continue
		}
		remember := func(trackCID string) {
			if mid := mids[trackCID]; mid != "" {
				if pending.syncwaveVisualMIDs == nil {
					pending.syncwaveVisualMIDs = make(map[string]struct{})
				}
				pending.syncwaveVisualMIDs[mid] = struct{}{}
			}
		}
		remember(cid)
		for _, codec := range info.GetCodecs() {
			remember(codec.GetCid())
			remember(codec.GetSdpCid())
		}
		allRetired := len(pending.syncwaveVisualMIDs) > 0
		for mid := range pending.syncwaveVisualMIDs {
			if !retired[mid] {
				allRetired = false
				break
			}
		}
		if allRetired {
			trackID := livekit.TrackID(info.GetSid())
			p.releasePendingTrackLocked(trackID)
			p.pubLogger.Debugw("syncwave visual publication retired", "trackID", trackID, "pending", true)
		}
	}
}
