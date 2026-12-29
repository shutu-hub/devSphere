package client

import (
	"errors"
	"time"

	"github.com/livekit/protocol/livekit"
)

type fixturePublishedTrack struct {
	track    *livekit.TrackInfo
	observed time.Time
}

func (c *RTCClient) awaitFixturePublishedTrack(cid, mime, name string, kind livekit.TrackType) (*livekit.TrackInfo, error) {
	responses := make(chan fixturePublishedTrack, 1)
	c.lock.Lock()
	if _, pending := c.pendingPublishedTracks[cid]; pending {
		c.lock.Unlock()
		return nil, errors.New("publication already pending for track")
	}
	c.pendingPublishedTracks[cid] = responses
	c.lock.Unlock()
	defer func() {
		c.lock.Lock()
		delete(c.pendingPublishedTracks, cid)
		c.lock.Unlock()
	}()
	if err := c.SendAddTrack(cid, mime, name, kind); err != nil {
		return nil, err
	}
	deadline := time.Now().Add(5 * time.Second)
	timer := time.NewTimer(time.Until(deadline))
	defer timer.Stop()
	var result fixturePublishedTrack
	select {
	case result = <-responses:
	case <-c.ctx.Done():
		return nil, c.ctx.Err()
	case <-timer.C:
		// A timely response can already be queued when the waiter resumes at its deadline.
		select {
		case result = <-responses:
		default:
		}
	}
	if result.track == nil || result.observed.After(deadline) {
		return nil, errors.New("could not publish track after timeout")
	}
	return result.track, nil
}
