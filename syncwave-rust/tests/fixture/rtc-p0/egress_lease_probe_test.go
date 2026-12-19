// Included only when probing the egress lease overlay.
package test

import (
	"fmt"
	"net/http"
	"testing"
	"time"

	"github.com/stretchr/testify/require"

	"github.com/livekit/livekit-server/pkg/sfu"
	"github.com/livekit/protocol/livekit"
)

func TestSyncwaveP0LeaseStopsMediaAtEgress(t *testing.T) {
	_, stop := setupSingleNodeTest(t.Name())
	defer stop()
	sender := createRTCClient("lease-sender", defaultServerPort, testRTCServicePathv1, nil)
	defer sender.Stop()
	receiver := createRTCClient("lease-receiver", defaultServerPort, testRTCServicePathv1, nil)
	defer receiver.Stop()
	waitUntilConnected(t, sender, receiver)

	forward, err := sender.AddStaticTrack("audio/opus", "leased-audio", "leased-audio")
	require.NoError(t, err)
	defer forward.Stop()
	reverse, err := receiver.AddStaticTrack("audio/opus", "reverse-audio", "reverse-audio")
	require.NoError(t, err)
	defer reverse.Stop()
	require.Eventually(t, func() bool {
		return receiver.BytesReceived() > 128 && sender.BytesReceived() > 128
	}, 5*time.Second, 20*time.Millisecond)

	api := livekit.NewRoomServiceJSONClient(fmt.Sprintf("http://localhost:%d", defaultServerPort),
		&http.Client{Timeout: 5 * time.Second})
	info, err := api.GetParticipant(contextWithToken(adminRoomToken(testRoom)),
		&livekit.RoomParticipantIdentity{Room: testRoom, Identity: "lease-sender"})
	require.NoError(t, err)
	require.Len(t, info.Tracks, 1)
	issued := time.Now()
	deadline := issued.Add(2 * time.Second)
	trackFence, clearTrack := sfu.P0SetTrackLease(livekit.TrackID(info.Tracks[0].Sid), deadline)
	defer clearTrack()
	receiveFence, clearReceive := sfu.P0SetSubscriberLease(sender.ID(), deadline)
	defer clearReceive()

	forwardBefore, reverseBefore := receiver.BytesReceived(), sender.BytesReceived()
	require.Eventually(t, func() bool {
		return receiver.BytesReceived() > forwardBefore && sender.BytesReceived() > reverseBefore
	}, 700*time.Millisecond, 20*time.Millisecond)
	require.Eventually(t, func() bool {
		return trackFence.Dropped() > 0 && receiveFence.Dropped() > 0
	}, time.Until(issued.Add(3*time.Second)), 10*time.Millisecond)
	suppressedAt := time.Since(issued)
	time.Sleep(150 * time.Millisecond) // allow already-emitted UDP packets to drain
	finalForward, finalReverse := receiver.BytesReceived(), sender.BytesReceived()
	time.Sleep(900 * time.Millisecond)
	require.Equal(t, finalForward, receiver.BytesReceived())
	require.Equal(t, finalReverse, sender.BytesReceived())
	require.Greater(t, trackFence.Dropped(), uint64(1))
	require.Greater(t, receiveFence.Dropped(), uint64(1))
	t.Logf("P0 egress leases observed dropped RTP on both directions in %s", suppressedAt)
}
