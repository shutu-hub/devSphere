// Exercises actual LiveKit candidate processes started by the Rust fixture.
package test

import (
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"strconv"
	"sync/atomic"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"github.com/pion/rtp"
	"github.com/stretchr/testify/require"

	testclient "github.com/livekit/livekit-server/test/client"
	"github.com/livekit/protocol/livekit"
)

func connectCandidatePair(t *testing.T, port int, tokens [2]string) [2]*testclient.RTCClient {
	t.Helper()
	var pair [2]*testclient.RTCClient
	for i, token := range tokens {
		pair[i] = connectCandidatePeer(t, port, token)
	}
	waitUntilConnected(t, pair[:]...)
	for i, peer := range pair {
		publishCandidateAudio(t, peer, i)
	}
	require.Eventually(t, func() bool {
		return pair[0].BytesReceived() > 128 && pair[1].BytesReceived() > 128
	}, 5*time.Second, 20*time.Millisecond)
	return pair
}

func connectCandidatePeer(t *testing.T, port int, token string) *testclient.RTCClient {
	return connectCandidatePeerWithFilter(t, port, token, nil)
}

func connectCandidatePeerWithFilter(t *testing.T, port int, token string, filter func(*rtp.Packet) bool) *testclient.RTCClient {
	t.Helper()
	require.NotEmpty(t, token)
	opts := &testclient.Options{
		AutoSubscribe:       true,
		SubscriberRTPFilter: filter,
		SignalRequestInterceptor: func(msg *livekit.SignalRequest, next testclient.SignalRequestHandler) error {
			if track := msg.GetAddTrack(); track != nil {
				track.Source = livekit.TrackSource_MICROPHONE
			}
			return next(msg)
		},
	}
	if fault := os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT"); fault == "identity-restart" || fault == "media-node-pause" {
		opts.SignalResponseInterceptor = func(message *livekit.SignalResponse, next testclient.SignalResponseHandler) error {
			if join := message.GetJoin(); join != nil {
				join.IceServers = nil
			}
			return next(message)
		}
	}
	peer := createRTCClientWithToken(token, port, testRTCServicePathv1, opts)
	t.Cleanup(peer.Stop)
	return peer
}

func publishCandidateAudio(t *testing.T, peer *testclient.RTCClient, index int) {
	t.Helper()
	track, err := peer.AddStaticTrack("audio/opus", fmt.Sprintf("fixture-audio-%d", index), "fixture-audio")
	require.NoError(t, err)
	t.Cleanup(track.Stop)
}

func candidateControlPort(t *testing.T, key string) int {
	t.Helper()
	port, err := strconv.Atoi(os.Getenv(key))
	require.NoError(t, err)
	require.True(t, port > 0)
	return port
}

func requireCandidateDenied(t *testing.T, port int, path, params, token string, expected int) {
	t.Helper()
	require.Equal(t, expected, p0ValidationStatus(t, port, path, params, token))
	uri := fmt.Sprintf("ws://localhost:%d%s?%s", port, path, params)
	headers := make(http.Header)
	testclient.SetAuthorizationToken(headers, token)
	dialer := &websocket.Dialer{HandshakeTimeout: 4 * time.Second}
	connection, response, err := dialer.Dial(uri, headers)
	if connection != nil {
		_ = connection.Close()
	}
	require.NotNil(t, response)
	defer response.Body.Close()
	require.Equal(t, expected, response.StatusCode)
	require.Error(t, err)
}

func waitForCandidateMediaToStop(t *testing.T, pair [2]*testclient.RTCClient) {
	t.Helper()
	lastFirst, lastSecond := pair[0].BytesReceived(), pair[1].BytesReceived()
	quietSince := time.Now()
	require.Eventually(t, func() bool {
		first, second := pair[0].BytesReceived(), pair[1].BytesReceived()
		if first != lastFirst || second != lastSecond {
			lastFirst, lastSecond = first, second
			quietSince = time.Now()
		}
		return time.Since(quietSince) >= 350*time.Millisecond
	}, 3*time.Second, 20*time.Millisecond)
}

func TestSyncwaveCandidateCallEnd(t *testing.T) {
	port := candidateControlPort(t, "SYNCWAVE_RTC_P0_FIRST_PORT")
	tokens := [2]string{os.Getenv("SYNCWAVE_RTC_P0_FIRST_TOKEN"), os.Getenv("SYNCWAVE_RTC_P0_SECOND_TOKEN")}
	pair := connectCandidatePair(t, port, tokens)
	first, second := pair[0].BytesReceived(), pair[1].BytesReceived()
	require.Eventually(t, func() bool {
		return pair[0].BytesReceived() > first && pair[1].BytesReceived() > second
	}, time.Second, 20*time.Millisecond)
	fmt.Println("SYNCWAVE_P1_RTP_ACTIVE")

	control := json.NewDecoder(os.Stdin)
	reconnectEnabled := os.Getenv("SYNCWAVE_RTC_P1_MEDIA_RECONNECT") == "true"
	expireSeat := os.Getenv("SYNCWAVE_RTC_P1_MEDIA_EXPIRE") == "true"
	if reconnectEnabled || expireSeat {
		var disconnect struct{ Disconnect bool }
		require.NoError(t, control.Decode(&disconnect))
		require.True(t, disconnect.Disconnect)
		pair[1].Stop()
	}

	if reconnectEnabled {
		var reconnect struct{ Reconnect bool }
		require.NoError(t, control.Decode(&reconnect))
		require.True(t, reconnect.Reconnect)
		before := pair[0].BytesReceived()
		pair[1] = connectCandidatePeer(t, port, tokens[1])
		waitUntilConnected(t, pair[1])
		publishCandidateAudio(t, pair[1], 1)
		require.Eventually(t, func() bool {
			return pair[0].BytesReceived() > before && pair[1].BytesReceived() > 128
		}, 5*time.Second, 20*time.Millisecond)
		fmt.Println("SYNCWAVE_P1_RTP_RECONNECTED")
	}

	var end struct{ Ended bool }
	require.NoError(t, control.Decode(&end))
	require.True(t, end.Ended, "the end command must commit before observing its effect")
	if !expireSeat {
		waitForCandidateMediaToStop(t, pair)
		fmt.Println("SYNCWAVE_P1_RTP_STOPPED")
	}

	for _, token := range tokens {
		for _, signalPath := range testRTCServicePaths {
			for _, resume := range []bool{false, true} {
				route, params := makeP0JoinQuery(t, signalPath, resume)
				requireCandidateDenied(t, port, route, params, token, http.StatusForbidden)
			}
		}
	}
}

func TestSyncwaveCandidateOwnership(t *testing.T) {
	firstNode := candidateControlPort(t, "SYNCWAVE_RTC_P0_FIRST_PORT")
	secondNode := candidateControlPort(t, "SYNCWAVE_RTC_P0_SECOND_PORT")
	old := [2]string{os.Getenv("SYNCWAVE_RTC_P0_FIRST_TOKEN"), os.Getenv("SYNCWAVE_RTC_P0_SECOND_TOKEN")}
	for _, token := range old {
		require.NotEmpty(t, token)
		route, params := makeP0JoinQuery(t, testRTCServicePathv1, false)
		require.Equal(t, http.StatusOK, p0ValidationStatus(t, firstNode, route, params, token))
		status := p0ValidationStatus(t, secondNode, route, params, token)
		if status != http.StatusForbidden {
			t.Fatalf("CANDIDATE_WRONG_NODE expected=%d actual=%d", http.StatusForbidden, status)
		}
	}
	for _, port := range []int{firstNode, secondNode} {
		for _, path := range []string{"/whip", "/agent", "/twirp/livekit.RoomService/ListRooms"} {
			request, err := http.NewRequest(http.MethodPost, fmt.Sprintf("http://127.0.0.1:%d%s", port, path), nil)
			require.NoError(t, err)
			reply, err := (&http.Client{Timeout: 3 * time.Second}).Do(request)
			require.NoError(t, err)
			require.Equal(t, http.StatusNotFound, reply.StatusCode, "non-signaling route must not be reachable")
			require.NoError(t, reply.Body.Close())
		}
	}
	previous := connectCandidatePair(t, firstNode, old)
	fmt.Println("SYNCWAVE_P0_CANDIDATE_READY")

	control := json.NewDecoder(os.Stdin)
	var move struct{ Moved bool }
	require.NoError(t, control.Decode(&move))
	require.True(t, move.Moved, "room placement must commit before observing its effect")
	waitForCandidateMediaToStop(t, previous)
	fmt.Println("SYNCWAVE_P0_CANDIDATE_OLD_MEDIA_STOPPED")

	if os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT") == "postgres-restart" {
		for _, port := range []int{firstNode, secondNode} {
			for _, token := range old {
				for _, resume := range []bool{false, true} {
					route, params := makeP0JoinQuery(t, testRTCServicePathv1, resume)
					requireCandidateDenied(t, port, route, params, token, http.StatusServiceUnavailable)
				}
			}
		}
		fmt.Println("SYNCWAVE_P0_CANDIDATE_DB_OUTAGE_REJECTED")
	}

	var fresh struct{ Tokens [2]string }
	require.NoError(t, control.Decode(&fresh))
	mediaNodeExit := os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT") == "media-node-exit"
	oldNodeStatus := http.StatusForbidden
	if os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT") == "partition" {
		oldNodeStatus = http.StatusServiceUnavailable
	}
	for i, token := range fresh.Tokens {
		require.NotEqual(t, old[i], token)
		for _, signalPath := range testRTCServicePaths {
			for _, resume := range []bool{false, true} {
				route, params := makeP0JoinQuery(t, signalPath, resume)
				requireCandidateDenied(t, secondNode, route, params, old[i], http.StatusForbidden)
				if !mediaNodeExit {
					requireCandidateDenied(t, firstNode, route, params, old[i], oldNodeStatus)
					requireCandidateDenied(t, firstNode, route, params, token, oldNodeStatus)
				}
			}
		}
	}
	connectCandidatePair(t, secondNode, fresh.Tokens)
	if os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT") == "postgres-restart" {
		waitForCandidateMediaToStop(t, previous)
		fmt.Println("SYNCWAVE_P0_CANDIDATE_DB_RESTORED_FENCED")
	}
	fmt.Println("SYNCWAVE_P0_CANDIDATE_NEW_MEDIA_ACTIVE")
	if mediaNodeExit {
		var restarted struct{ RestartedPort int }
		require.NoError(t, control.Decode(&restarted))
		require.Positive(t, restarted.RestartedPort)
		for i, token := range fresh.Tokens {
			for _, signalPath := range testRTCServicePaths {
				for _, resume := range []bool{false, true} {
					route, params := makeP0JoinQuery(t, signalPath, resume)
					requireCandidateDenied(t, restarted.RestartedPort, route, params, old[i], http.StatusForbidden)
					requireCandidateDenied(t, restarted.RestartedPort, route, params, token, http.StatusForbidden)
				}
			}
		}
		fmt.Println("SYNCWAVE_P0_CANDIDATE_RESTARTED_NODE_FENCED")
	}
}

func TestSyncwaveCandidateIdentityRestart(t *testing.T) {
	primary := candidateControlPort(t, "SYNCWAVE_RTC_P0_FIRST_PORT")
	secondary := candidateControlPort(t, "SYNCWAVE_RTC_P0_SECOND_PORT")
	old := [2]string{os.Getenv("SYNCWAVE_RTC_P0_FIRST_TOKEN"), os.Getenv("SYNCWAVE_RTC_P0_SECOND_TOKEN")}
	active := connectCandidatePair(t, primary, old)
	fmt.Println("SYNCWAVE_IDENTITY_MEDIA_READY")

	control := json.NewDecoder(os.Stdin)
	var stopped struct{ Unreachable bool }
	require.NoError(t, control.Decode(&stopped))
	require.True(t, stopped.Unreachable)
	waitForCandidateMediaToStop(t, active)
	fmt.Println("SYNCWAVE_IDENTITY_MEDIA_STOPPED")
	t.Run("outage-admission", func(t *testing.T) {
		for i, token := range old {
			for _, signalPath := range testRTCServicePaths {
				t.Run(fmt.Sprintf("seat-%d-%d", i, signalPath), func(t *testing.T) {
					t.Parallel()
					for _, resume := range []bool{false, true} {
						route, params := makeP0JoinQuery(t, signalPath, resume)
						requireCandidateDenied(t, primary, route, params, token, http.StatusServiceUnavailable)
						requireCandidateDenied(t, secondary, route, params, token, http.StatusForbidden)
					}
				})
			}
		}
	})
	require.False(t, t.Failed(), "every outage authorization case must pass")
	fmt.Println("SYNCWAVE_IDENTITY_OUTAGE_REJECTED")
	for _, peer := range active {
		peer.Stop()
	}

	var fresh struct {
		Tokens                [2]string
		RevokedBeforeRecovery bool
	}
	require.NoError(t, control.Decode(&fresh))
	if fresh.RevokedBeforeRecovery {
		require.Empty(t, fresh.Tokens[0])
		for _, signalPath := range testRTCServicePaths {
			for _, resume := range []bool{false, true} {
				route, params := makeP0JoinQuery(t, signalPath, resume)
				requireCandidateDenied(t, primary, route, params, old[0], http.StatusForbidden)
			}
		}
		require.NotEqual(t, old[1], fresh.Tokens[1])
		surviving := connectCandidatePeer(t, primary, fresh.Tokens[1])
		waitUntilConnected(t, surviving)
		fmt.Println("SYNCWAVE_IDENTITY_ONE_SEAT_RESTORED")
		return
	}
	for i, token := range fresh.Tokens {
		require.NotEqual(t, old[i], token)
	}
	recovered := connectCandidatePair(t, primary, fresh.Tokens)
	fmt.Println("SYNCWAVE_IDENTITY_MEDIA_RESTORED")

	var logout struct{ Applied bool }
	require.NoError(t, control.Decode(&logout))
	require.True(t, logout.Applied)
	waitForCandidateMediaToStop(t, recovered)
	fmt.Println("SYNCWAVE_IDENTITY_LOGOUT_MEDIA_STOPPED")
	for _, token := range []string{old[0], fresh.Tokens[0]} {
		for _, signalPath := range testRTCServicePaths {
			for _, resume := range []bool{false, true} {
				route, params := makeP0JoinQuery(t, signalPath, resume)
				requireCandidateDenied(t, primary, route, params, token, http.StatusForbidden)
			}
		}
	}
	route, params := makeP0JoinQuery(t, testRTCServicePathv1, false)
	require.Equal(t, http.StatusOK, p0ValidationStatus(t, primary, route, params, fresh.Tokens[1]))
}

func TestSyncwaveCandidatePauseRevocation(t *testing.T) {
	port := candidateControlPort(t, "SYNCWAVE_RTC_P0_FIRST_PORT")
	tokens := [2]string{os.Getenv("SYNCWAVE_RTC_P0_FIRST_TOKEN"), os.Getenv("SYNCWAVE_RTC_P0_SECOND_TOKEN")}
	var payloadBytes [2]atomic.Uint64
	var payloadPackets [2]atomic.Uint64
	var paired [2]*testclient.RTCClient
	for i, token := range tokens {
		paired[i] = connectCandidatePeerWithFilter(t, port, token, func(packet *rtp.Packet) bool {
			if len(packet.Payload) != 0 {
				payloadBytes[i].Add(uint64(len(packet.Payload)))
				payloadPackets[i].Add(1)
			}
			return true
		})
	}
	waitUntilConnected(t, paired[:]...)
	for i, peer := range paired {
		publishCandidateAudio(t, peer, i)
	}
	require.Eventually(t, func() bool {
		return paired[0].BytesReceived() > 128 && paired[1].BytesReceived() > 128
	}, 5*time.Second, 20*time.Millisecond)
	fmt.Println("SYNCWAVE_PAUSE_MEDIA_READY")

	control := json.NewDecoder(os.Stdin)
	var pause struct{ Paused bool }
	require.NoError(t, control.Decode(&pause))
	require.True(t, pause.Paused)
	waitForCandidateMediaToStop(t, paired)
	fmt.Println("SYNCWAVE_PAUSE_MEDIA_QUIET")

	var baseline struct{ CaptureBaseline bool }
	require.NoError(t, control.Decode(&baseline))
	require.True(t, baseline.CaptureBaseline)
	stopFirst, stopSecond := paired[0].BytesReceived(), paired[1].BytesReceived()
	beforePayload := [2]uint64{payloadBytes[0].Load(), payloadBytes[1].Load()}
	beforePackets := [2]uint64{payloadPackets[0].Load(), payloadPackets[1].Load()}
	fmt.Println("SYNCWAVE_PAUSE_PRE_RESUME_BASELINE")

	var resume struct{ Resumed, Partition bool }
	require.NoError(t, control.Decode(&resume))
	require.True(t, resume.Resumed)
	time.Sleep(1300 * time.Millisecond)
	fmt.Printf("SYNCWAVE_PAUSE_WIRE after_resume_ms=1300 rtp_byte_delta=%d,%d payload_byte_delta=%d,%d payload_packet_delta=%d,%d\n",
		paired[0].BytesReceived()-stopFirst, paired[1].BytesReceived()-stopSecond,
		payloadBytes[0].Load()-beforePayload[0], payloadBytes[1].Load()-beforePayload[1],
		payloadPackets[0].Load()-beforePackets[0], payloadPackets[1].Load()-beforePackets[1])
	require.Equal(t, stopFirst, paired[0].BytesReceived(), "no RTP may reach the revoked receiver after resume")
	require.Equal(t, stopSecond, paired[1].BytesReceived(), "queued RTP from a revoked sender must be discarded after resume")
	expected := http.StatusForbidden
	if resume.Partition {
		expected = http.StatusServiceUnavailable
	}
	for _, signalPath := range testRTCServicePaths {
		for _, reconnect := range []bool{false, true} {
			route, params := makeP0JoinQuery(t, signalPath, reconnect)
			requireCandidateDenied(t, port, route, params, tokens[0], expected)
		}
	}
	require.Equal(t, stopFirst, paired[0].BytesReceived())
	require.Equal(t, stopSecond, paired[1].BytesReceived())
	fmt.Println("SYNCWAVE_PAUSE_RESUMED_FENCED")
}
