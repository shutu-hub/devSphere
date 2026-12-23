package test

import (
	"encoding/json"
	"fmt"
	"os"
	"sync/atomic"
	"testing"
	"time"

	testclient "github.com/livekit/livekit-server/test/client"
	"github.com/livekit/protocol/livekit"
	"github.com/pion/rtp"
	"github.com/pion/webrtc/v4"
	"github.com/pion/webrtc/v4/pkg/media"
	"github.com/stretchr/testify/require"
)

type publicationResult struct {
	cid    string
	track  *livekit.TrackInfo
	reason livekit.RequestResponse_Reason
}

type quotaPeer struct {
	client  *testclient.RTCClient
	source  atomic.Int32
	results chan publicationResult
}

func openQuotaPeer(t *testing.T, port int, token string, subscribe bool) *quotaPeer {
	return openMediaFixturePeer(t, port, token, subscribe, nil)
}

func openMediaFixturePeer(t *testing.T, port int, token string, subscribe bool, filter func(*rtp.Packet) bool) *quotaPeer {
	t.Helper()
	peer, opts := mediaFixturePeer(subscribe, filter)
	peer.client = createRTCClientWithToken(token, port, testRTCServicePathv1, opts)
	t.Cleanup(peer.client.Stop)
	return peer
}

func mediaFixturePeer(subscribe bool, filter func(*rtp.Packet) bool) (*quotaPeer, *testclient.Options) {
	peer := &quotaPeer{results: make(chan publicationResult, 32)}
	opts := &testclient.Options{
		AutoSubscribe:       subscribe,
		SubscriberRTPFilter: filter,
		SignalRequestInterceptor: func(message *livekit.SignalRequest, next testclient.SignalRequestHandler) error {
			if request := message.GetAddTrack(); request != nil {
				request.Source = livekit.TrackSource(peer.source.Load())
			}
			return next(message)
		},
		SignalResponseInterceptor: func(message *livekit.SignalResponse, next testclient.SignalResponseHandler) error {
			if published := message.GetTrackPublished(); published != nil {
				peer.results <- publicationResult{cid: published.Cid, track: published.Track}
			}
			if result := message.GetRequestResponse(); result != nil && result.GetAddTrack() != nil && result.Reason != livekit.RequestResponse_OK {
				peer.results <- publicationResult{cid: result.GetAddTrack().Cid, reason: result.Reason}
			}
			return next(message)
		},
	}
	return peer, opts
}

func (p *quotaPeer) signal(t *testing.T, source livekit.TrackSource, cid string) publicationResult {
	t.Helper()
	p.source.Store(int32(source))
	require.NoError(t, p.client.SendAddTrack(cid, "video/VP8", cid, livekit.TrackType_VIDEO))
	return p.awaitPublication(t, cid)
}

func (p *quotaPeer) awaitPublication(t *testing.T, cid string) publicationResult {
	t.Helper()
	deadline := time.After(5 * time.Second)
	for {
		select {
		case result := <-p.results:
			if result.cid == cid {
				return result
			}
		case <-deadline:
			t.Fatalf("no publication response for %s", cid)
		}
	}
}

func (p *quotaPeer) publish(t *testing.T, source livekit.TrackSource, cid string) testclient.TrackWriter {
	t.Helper()
	p.source.Store(int32(source))
	writer, err := p.client.AddStaticTrack("video/VP8", cid, cid)
	require.NoError(t, err)
	t.Cleanup(writer.Stop)
	return writer
}

func countQuotaTracks(client *testclient.RTCClient, source livekit.TrackSource) int {
	count := 0
	for _, participant := range client.RemoteParticipants() {
		for _, track := range participant.Tracks {
			if track.Source == source {
				count++
			}
		}
	}
	return count
}

func requireQuotaLimit(t *testing.T, result publicationResult) {
	t.Helper()
	require.Nil(t, result.track, "a track over quota received a publication acknowledgment")
	require.Equal(t, livekit.RequestResponse_LIMIT_EXCEEDED, result.reason)
}

func TestSyncwavePublishQuota(t *testing.T) {
	port := candidateControlPort(t, "SYNCWAVE_RTC_P0_FIRST_PORT")
	var tokens []string
	require.NoError(t, json.Unmarshal([]byte(os.Getenv("SYNCWAVE_RTC_QUOTA_TOKENS")), &tokens))
	require.Len(t, tokens, 16)
	peers := make([]*quotaPeer, len(tokens))
	clients := make([]*testclient.RTCClient, len(tokens))
	for i, token := range tokens {
		peers[i] = openQuotaPeer(t, port, token, i == 15)
		clients[i] = peers[i].client
	}
	waitUntilConnected(t, clients...)
	observer := clients[15]
	var cameraOwner testclient.TrackWriter
	for i := range 7 {
		writer := peers[i].publish(t, livekit.TrackSource_CAMERA, fmt.Sprintf("camera-%d", i))
		if i == 0 {
			cameraOwner = writer
		}
	}
	require.Eventually(t, func() bool { return countQuotaTracks(observer, livekit.TrackSource_CAMERA) == 7 }, 6*time.Second, 25*time.Millisecond)
	late, err := webrtc.NewTrackLocalStaticSample(webrtc.RTPCodecCapability{MimeType: "video/VP8"}, "pending-camera", "pending-camera")
	require.NoError(t, err)
	peers[7].source.Store(int32(livekit.TrackSource_CAMERA))
	_, err = clients[7].AddTrack(late, "", testclient.AddTrackNoWriter())
	require.NoError(t, err)
	requireQuotaLimit(t, peers[8].signal(t, livekit.TrackSource_CAMERA, "ninth-camera"))
	fmt.Println("SYNCWAVE_RTC_QUOTA_CAMERA_LIMIT")
	requireQuotaLimit(t, peers[0].signal(t, livekit.TrackSource_CAMERA, "second-camera-same-seat"))
	screenOwner := peers[9].publish(t, livekit.TrackSource_SCREEN_SHARE, "screen-first")
	require.Eventually(t, func() bool { return countQuotaTracks(observer, livekit.TrackSource_SCREEN_SHARE) == 1 }, 6*time.Second, 25*time.Millisecond)
	requireQuotaLimit(t, peers[10].signal(t, livekit.TrackSource_SCREEN_SHARE, "screen-second"))
	fmt.Println("SYNCWAVE_RTC_QUOTA_SCREEN_LIMIT")

	time.Sleep(10 * time.Second)
	peers[8].publish(t, livekit.TrackSource_CAMERA, "camera-after-pending-timeout")
	require.Eventually(t, func() bool { return countQuotaTracks(observer, livekit.TrackSource_CAMERA) == 8 }, 6*time.Second, 25*time.Millisecond)
	requireQuotaLimit(t, peers[11].signal(t, livekit.TrackSource_CAMERA, "ninth-live-camera"))
	for range 4 {
		require.NoError(t, late.WriteSample(media.Sample{Data: []byte{0, 0xff, 0xff, 0xff, 0xff}, Duration: 20 * time.Millisecond}))
		time.Sleep(30 * time.Millisecond)
	}
	staleOwner := clients[7].ID()
	require.Never(t, func() bool {
		for _, participant := range observer.RemoteParticipants() {
			if participant.Sid == string(staleOwner) && len(participant.Tracks) != 0 {
				return true
			}
		}
		return countQuotaTracks(observer, livekit.TrackSource_CAMERA) != 8
	}, 650*time.Millisecond, 25*time.Millisecond)
	fmt.Println("SYNCWAVE_RTC_QUOTA_PENDING_RELEASED")

	cameraOwner.Stop()
	screenOwner.Stop()
	for _, index := range []int{0, 9} {
		published := clients[index].GetPublishedTrackIDs()
		require.Len(t, published, 1)
		require.NoError(t, clients[index].SyncwaveUnpublishFixture(published[0]))
	}
	require.Eventually(t, func() bool {
		return countQuotaTracks(observer, livekit.TrackSource_CAMERA) == 7 && countQuotaTracks(observer, livekit.TrackSource_SCREEN_SHARE) == 0
	}, 6*time.Second, 25*time.Millisecond)
	replacement := peers[11].publish(t, livekit.TrackSource_CAMERA, "camera-after-owner-unpublished")
	peers[10].publish(t, livekit.TrackSource_SCREEN_SHARE, "screen-after-owner-left")
	require.Eventually(t, func() bool {
		return countQuotaTracks(observer, livekit.TrackSource_CAMERA) == 8 && countQuotaTracks(observer, livekit.TrackSource_SCREEN_SHARE) == 1 && observer.BytesReceived() > 160
	}, 6*time.Second, 25*time.Millisecond)
	fmt.Println("SYNCWAVE_RTC_QUOTA_RELEASED_AND_REUSED")

	replacement.Stop()
	published := clients[11].GetPublishedTrackIDs()
	require.Len(t, published, 1)
	require.NoError(t, clients[11].SyncwaveUnpublishFixture(published[0]))
	require.Eventually(t, func() bool { return countQuotaTracks(observer, livekit.TrackSource_CAMERA) == 7 }, 6*time.Second, 25*time.Millisecond)
	results := make(chan error, 2)
	for _, index := range []int{12, 13} {
		peers[index].source.Store(int32(livekit.TrackSource_CAMERA))
		go func() {
			cid := fmt.Sprintf("concurrent-camera-%d", index)
			results <- clients[index].SendAddTrack(cid, "video/VP8", cid, livekit.TrackType_VIDEO)
		}()
	}
	require.NoError(t, <-results)
	require.NoError(t, <-results)
	approved := 0
	for _, index := range []int{12, 13} {
		result := peers[index].awaitPublication(t, fmt.Sprintf("concurrent-camera-%d", index))
		if result.track != nil {
			approved++
		} else {
			requireQuotaLimit(t, result)
		}
	}
	require.Equal(t, 1, approved)
	fmt.Println("SYNCWAVE_RTC_QUOTA_ONE_CONCURRENT_WINNER")
}
