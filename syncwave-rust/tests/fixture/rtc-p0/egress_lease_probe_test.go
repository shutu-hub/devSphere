// Included only when probing the egress lease overlay.
package test

import (
	"context"
	"fmt"
	"io"
	"net/http"
	"os"
	"sync/atomic"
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

func TestSyncwaveP0AuthorityLogoutStopsMedia(t *testing.T) {
	authority, err := sfu.P0NewLeaseAuthority(os.Getenv("SYNCWAVE_RTC_AUTHORITY_URL"), os.Getenv("SYNCWAVE_RTC_AUTHORITY_TOKEN"))
	require.NoError(t, err)
	defer authority.Close()
	_, stop := setupSingleNodeTest(t.Name())
	defer stop()
	sender := createRTCClient("authority-publisher", defaultServerPort, testRTCServicePathv1, nil)
	defer sender.Stop()
	receiver := createRTCClient("authority-subscriber", defaultServerPort, testRTCServicePathv1, nil)
	defer receiver.Stop()
	waitUntilConnected(t, sender, receiver)

	lease := &sfu.P0EgressLease{}
	clearSubscriber := sfu.P0BindSubscriberLease(sender.ID(), lease)
	defer clearSubscriber()
	forward, err := sender.AddStaticTrack("audio/opus", "authority-audio", "authority-audio")
	require.NoError(t, err)
	defer forward.Stop()
	reverse, err := receiver.AddStaticTrack("audio/opus", "reply-audio", "reply-audio")
	require.NoError(t, err)
	defer reverse.Stop()
	api := livekit.NewRoomServiceJSONClient(fmt.Sprintf("http://localhost:%d", defaultServerPort), &http.Client{Timeout: 3 * time.Second})
	ctx := contextWithToken(adminRoomToken(testRoom))
	var publication livekit.TrackID
	require.Eventually(t, func() bool {
		info, err := api.GetParticipant(ctx, &livekit.RoomParticipantIdentity{Room: testRoom, Identity: "authority-publisher"})
		if err == nil && len(info.Tracks) == 1 {
			publication = livekit.TrackID(info.Tracks[0].Sid)
			return true
		}
		return false
	}, 4*time.Second, 40*time.Millisecond)
	clearTrack := sfu.P0BindTrackLease(publication, lease)
	defer clearTrack()

	renewal := []sfu.P0LeaseRenewal{{
		Check: sfu.P0LeaseCheck{
			CallID: os.Getenv("SYNCWAVE_RTC_AUTHORITY_CALL"), RoomGeneration: 1,
			ParticipantID: os.Getenv("SYNCWAVE_RTC_AUTHORITY_PARTICIPANT"), SeatGeneration: 1,
		},
		Lease: &lease.MediaLease,
	}}
	renewContext, cancel := context.WithCancel(context.Background())
	defer cancel()
	require.NoError(t, authority.Renew(renewContext, renewal))
	renewDone := make(chan struct{})
	var renewFailures atomic.Uint64
	go func() {
		defer close(renewDone)
		tick := time.NewTicker(250 * time.Millisecond)
		defer tick.Stop()
		for {
			select {
			case <-tick.C:
				// An unavailable authority never extends the last successful deadline.
				if err := authority.Renew(renewContext, renewal); err != nil {
					renewFailures.Add(1)
				}
			case <-renewContext.Done():
				return
			}
		}
	}()
	defer func() { cancel(); <-renewDone }()

	initialIn, initialOut := sender.BytesReceived(), receiver.BytesReceived()
	require.Eventually(t, func() bool {
		return sender.BytesReceived() > initialIn+128 && receiver.BytesReceived() > initialOut+128
	}, 4*time.Second, 20*time.Millisecond)
	beforeDrop := lease.Dropped()
	beforeFailure := renewFailures.Load()
	fmt.Println("SYNCWAVE_P0_MEDIA_READY")
	var marker [1]byte
	_, err = io.ReadFull(os.Stdin, marker[:])
	require.NoError(t, err)
	require.Equal(t, byte('1'), marker[0])

	lastIn, lastOut := sender.BytesReceived(), receiver.BytesReceived()
	quietSince := time.Now()
	require.Eventually(t, func() bool {
		in, out := sender.BytesReceived(), receiver.BytesReceived()
		if in != lastIn || out != lastOut {
			lastIn, lastOut = in, out
			quietSince = time.Now()
		}
		return lease.Dropped() > beforeDrop && time.Since(quietSince) >= 350*time.Millisecond
	}, 3*time.Second, 20*time.Millisecond)
	if os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT") == "partition" {
		require.Greater(t, renewFailures.Load(), beforeFailure)
	}
	fmt.Println("SYNCWAVE_P0_MEDIA_STOPPED")
}
