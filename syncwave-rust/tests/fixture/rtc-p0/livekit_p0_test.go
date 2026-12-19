package test

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/base64"
	"encoding/pem"
	"fmt"
	"math/big"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"github.com/stretchr/testify/require"
	"google.golang.org/protobuf/proto"

	"github.com/livekit/livekit-server/pkg/config"
	"github.com/livekit/livekit-server/pkg/rtc/types"
	testclient "github.com/livekit/livekit-server/test/client"
	"github.com/livekit/protocol/livekit"
)

// Both HTTP entry points read the same isolated Redis revocation store.
func TestSyncwaveP0CrossNodeRevocation(t *testing.T) {
	_, _, stop := setupMultiNodeTestWithConfig(t.Name(), func(conf *config.Config) {
		conf.TokenRevocation.Enabled = true
	})
	defer stop()

	for _, signalPath := range testRTCServicePaths {
		t.Run(signalPath.String(), func(t *testing.T) {
			identity := "revocation-" + signalPath.String()
			joinJWT := joinToken(testRoom, identity, nil)
			first := createRTCClientWithToken(joinJWT, defaultServerPort, signalPath, nil)
			t.Cleanup(first.Stop)
			waitUntilConnected(t, first)
			require.Eventually(t, func() bool { return first.RefreshToken() != "" }, 8*time.Second, 20*time.Millisecond)
			refreshedJWT := first.RefreshToken()

			ctx := contextWithToken(adminRoomToken(testRoom))
			// Send the moderation command to the other node from the original join.
			control := livekit.NewRoomServiceJSONClient(
				fmt.Sprintf("http://localhost:%d", secondServerPort),
				&http.Client{Timeout: 5 * time.Second},
			)
			_, err := control.RemoveParticipant(ctx, &livekit.RoomParticipantIdentity{
				Room: testRoom, Identity: identity, RevokeTokenTs: time.Now().Add(15 * time.Second).Unix(),
			})
			require.NoError(t, err)

			for _, port := range []int{defaultServerPort, secondServerPort} {
				for _, credential := range []struct{ name, token string }{
					{"original", joinJWT}, {"server-refreshed", refreshedJWT},
				} {
					t.Run(fmt.Sprintf("%d/%s", port, credential.name), func(t *testing.T) {
						for _, reconnect := range []bool{false, true} {
							path, params := makeP0JoinQuery(t, signalPath, reconnect)
							uri := fmt.Sprintf("ws://localhost:%d%s?%s", port, path, params)
							headers := make(http.Header)
							testclient.SetAuthorizationToken(headers, credential.token)
							dialer := &websocket.Dialer{HandshakeTimeout: 5 * time.Second}
							conn, response, err := dialer.Dial(uri, headers)
							if conn != nil {
								_ = conn.Close()
							}
							require.Error(t, err)
							require.NotNil(t, response)
							require.Equal(t, http.StatusUnauthorized, response.StatusCode)
							require.NoError(t, response.Body.Close())
							require.Equal(t, http.StatusUnauthorized, p0ValidationStatus(t, port, path, params, credential.token))
						}
						path, params := makeP0JoinQuery(t, signalPath, false)
						require.Equal(t, http.StatusOK, p0ValidationStatus(t, port, path, params, joinToken(testRoom, "still-authorized", nil)))
					})
				}
			}
		})
	}
}

func makeP0JoinQuery(t *testing.T, signalPath testRTCServicePath, reconnect bool) (string, string) {
	t.Helper()
	opts := &testclient.Options{AutoSubscribe: true}
	testRTCServicePathToTestClientOptions(signalPath, opts)
	query := make(url.Values)
	if opts.UseJoinRequestQueryParam {
		join, err := proto.Marshal(&livekit.JoinRequest{
			ClientInfo:         &livekit.ClientInfo{Sdk: livekit.ClientInfo_GO, Protocol: int32(types.CurrentProtocol)},
			ConnectionSettings: &livekit.ConnectionSettings{AutoSubscribe: true},
			Reconnect:          reconnect,
		})
		require.NoError(t, err)
		wrapped, err := proto.Marshal(&livekit.WrappedJoinRequest{JoinRequest: join})
		require.NoError(t, err)
		query.Set("join_request", base64.URLEncoding.EncodeToString(wrapped))
	} else {
		query.Set("protocol", fmt.Sprint(types.CurrentProtocol))
		query.Set("sdk", "go")
		query.Set("auto_subscribe", "true")
		if reconnect {
			query.Set("reconnect", "true")
		}
	}
	return opts.RTCServicePath, query.Encode()
}

func p0ValidationStatus(t *testing.T, port int, path, params, token string) int {
	t.Helper()
	request, err := http.NewRequest(http.MethodGet,
		fmt.Sprintf("http://localhost:%d%s/validate?%s", port, path, params), nil)
	require.NoError(t, err)
	testclient.SetAuthorizationToken(request.Header, token)
	response, err := (&http.Client{Timeout: 5 * time.Second}).Do(request)
	require.NoError(t, err)
	defer response.Body.Close()
	return response.StatusCode
}

func TestSyncwaveP0NativeContinuesMediaDuringControlOutage(t *testing.T) {
	require.Equal(t, "true", os.Getenv("SYNCWAVE_RTC_P0_ISOLATED"), "this test pauses an isolated fixture Redis")
	_, _, stop := setupMultiNodeTestWithConfig(t.Name(), func(conf *config.Config) {
		conf.TokenRevocation.Enabled = true
	})
	defer stop()
	publisher := createRTCClient("outage-publisher", defaultServerPort, testRTCServicePathv1, nil)
	defer publisher.Stop()
	subscriber := createRTCClient("outage-subscriber", secondServerPort, testRTCServicePathv1, nil)
	defer subscriber.Stop()
	waitUntilConnected(t, publisher, subscriber)
	audio, err := publisher.AddStaticTrack("audio/opus", "outage-audio", "outage-audio")
	require.NoError(t, err)
	defer audio.Stop()
	require.Eventually(t, func() bool { return subscriber.BytesReceived() > 128 }, 5*time.Second, 20*time.Millisecond)

	redis := redisClient()
	defer redis.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	require.NoError(t, redis.Do(ctx, "CLIENT", "PAUSE", 6500, "ALL").Err())
	defer func() {
		ctx, cancel := context.WithTimeout(context.Background(), 9*time.Second)
		defer cancel()
		require.NoError(t, redis.Do(ctx, "CLIENT", "UNPAUSE").Err())
	}()

	started := time.Now()
	httpClient := &http.Client{Timeout: 900 * time.Millisecond}
	control := livekit.NewRoomServiceJSONClient(fmt.Sprintf("http://localhost:%d", secondServerPort), httpClient)
	_, err = control.RemoveParticipant(contextWithToken(adminRoomToken(testRoom)), &livekit.RoomParticipantIdentity{
		Room: testRoom, Identity: "outage-publisher", RevokeTokenTs: time.Now().Add(time.Second).Unix(),
	})
	require.Error(t, err)
	if remaining := 3200*time.Millisecond - time.Since(started); remaining > 0 {
		time.Sleep(remaining)
	}
	previous := subscriber.BytesReceived()
	require.Eventually(t, func() bool { return subscriber.BytesReceived() > previous }, 900*time.Millisecond, 20*time.Millisecond)
	t.Logf("Unpatched SFU still received media after %s with control unavailable", time.Since(started))
}

func TestSyncwaveP0TurnTLS(t *testing.T) {
	const host = "turn.syncwave.test"
	certFile, keyFile, roots := generateP0TurnCertificate(t, host)
	t.Setenv("SSL_CERT_FILE", certFile)
	s := createSingleNodeServer(func(conf *config.Config) {
		conf.TURN.Enabled = true
		conf.TURN.Domain = host
		conf.TURN.TLSPort = 443
		conf.TURN.UDPPort = 0
		conf.TURN.CertFile = certFile
		conf.TURN.KeyFile = keyFile
		conf.TURN.AllowRestrictedPeerCIDRs = []string{"10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"}
	})
	go func() {
		if err := s.Start(); err != nil {
			t.Error(err)
		}
	}()
	defer s.Stop(true)
	waitForServerToStart(s)
	// The client must be able to validate the actual TLS listener and peer name.
	connection, err := tls.Dial("tcp", host+":443", &tls.Config{
		RootCAs: roots, MinVersion: tls.VersionTLS12, ServerName: host,
	})
	require.NoError(t, err)
	require.NotEmpty(t, connection.ConnectionState().VerifiedChains)
	require.NoError(t, connection.Close())

	publisher := createRTCClient("tls-publisher", defaultServerPort, testRTCServicePathv1,
		&testclient.Options{ForceRelay: true, AutoSubscribe: true})
	defer publisher.Stop()
	subscriber := createRTCClient("tls-subscriber", defaultServerPort, testRTCServicePathv1,
		&testclient.Options{ForceRelay: true, AutoSubscribe: true})
	defer subscriber.Stop()
	waitUntilConnected(t, publisher, subscriber)
	require.Eventually(t, func() bool {
		return publisher.IsLocalCandidateRelaySelected() && subscriber.IsLocalCandidateRelaySelected()
	}, 8*time.Second, 20*time.Millisecond)

	audio, err := publisher.AddStaticTrack("audio/opus", "audio", "test-audio")
	require.NoError(t, err)
	defer audio.Stop()
	returnAudio, err := subscriber.AddStaticTrack("audio/opus", "return-audio", "return-audio")
	require.NoError(t, err)
	defer returnAudio.Stop()
	require.Eventually(t, func() bool {
		return subscriber.BytesReceived() >= 120 && publisher.BytesReceived() >= 120
	}, 10*time.Second, 20*time.Millisecond)
	t.Logf("TURN/TLS bidirectional RTP bytes %d/%d", subscriber.BytesReceived(), publisher.BytesReceived())
}

func generateP0TurnCertificate(t *testing.T, host string) (string, string, *x509.CertPool) {
	t.Helper()
	public, private, err := ed25519.GenerateKey(rand.Reader)
	require.NoError(t, err)
	now := time.Now()
	template := &x509.Certificate{
		SerialNumber: big.NewInt(1),
		Subject:      pkix.Name{CommonName: host}, DNSNames: []string{host},
		NotBefore: now.Add(-time.Minute), NotAfter: now.Add(30 * time.Minute),
		KeyUsage:              x509.KeyUsageDigitalSignature | x509.KeyUsageCertSign,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		BasicConstraintsValid: true, IsCA: true,
	}
	cert, err := x509.CreateCertificate(rand.Reader, template, template, public, private)
	require.NoError(t, err)
	privateDER, err := x509.MarshalPKCS8PrivateKey(private)
	require.NoError(t, err)
	dir := t.TempDir()
	certPath, keyPath := filepath.Join(dir, "turn.crt"), filepath.Join(dir, "turn.key")
	certPEM := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: cert})
	require.NoError(t, os.WriteFile(certPath, certPEM, 0o600))
	require.NoError(t, os.WriteFile(keyPath, pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: privateDER}), 0o600))
	roots := x509.NewCertPool()
	require.True(t, roots.AppendCertsFromPEM(certPEM))
	return certPath, keyPath, roots
}
