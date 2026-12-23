package sfu

import (
	"fmt"
	"testing"
	"time"

	"github.com/livekit/protocol/livekit"
	"github.com/stretchr/testify/require"
)

func TestSyncwavePublicationExpiryAndGeneration(t *testing.T) {
	now := time.Now()
	slots := make(syncwavePublications)
	first := syncwavePublishRoom{call: "41", generation: 1}
	second := syncwavePublishRoom{call: "41", generation: 2}
	for i := range 7 {
		owner := livekit.ParticipantID(fmt.Sprintf("P%d", i))
		track := livekit.TrackID(fmt.Sprintf("C%d", i))
		require.True(t, slots.reserve(first, owner, track, livekit.TrackSource_CAMERA, now))
		require.True(t, slots.activate(first, owner, track, livekit.TrackSource_CAMERA, now))
	}
	require.True(t, slots.reserve(first, "P7", "C7", livekit.TrackSource_CAMERA, now))
	require.False(t, slots.reserve(first, "P8", "C8", livekit.TrackSource_CAMERA, now))
	require.True(t, slots.reserve(second, "P7", "C7", livekit.TrackSource_CAMERA, now))
	require.True(t, slots.reserve(first, "P0", "S0", livekit.TrackSource_SCREEN_SHARE, now))
	require.False(t, slots.reserve(first, "P8", "S1", livekit.TrackSource_SCREEN_SHARE, now))
	require.True(t, slots.activate(first, "P0", "S0", livekit.TrackSource_SCREEN_SHARE, now))

	later := now.Add(syncwavePublishNegotiation)
	require.True(t, slots.reserve(first, "P8", "C8", livekit.TrackSource_CAMERA, later))
	require.False(t, slots.activate(first, "P7", "C7", livekit.TrackSource_CAMERA, later))
	require.False(t, slots.activate(first, "P7", "C8", livekit.TrackSource_CAMERA, later))
	require.True(t, slots.activate(first, "P8", "C8", livekit.TrackSource_CAMERA, later))
	require.False(t, slots.reserve(first, "P9", "C9", livekit.TrackSource_CAMERA, later))
	slots.release(first, "P9", "C8")
	require.False(t, slots.reserve(first, "P9", "C9", livekit.TrackSource_CAMERA, later))
	slots.closeSession(first, "P0")
	require.True(t, slots.reserve(first, "P9", "C9", livekit.TrackSource_CAMERA, later))
	require.True(t, slots.reserve(first, "P9", "S9", livekit.TrackSource_SCREEN_SHARE, later))
	require.Contains(t, slots[second], livekit.TrackID("C7"))
}
