// The protected upstream entry path, used with real Collaboration issuer and lease authority.
package test

import (
	"fmt"
	"io"
	"net/http"
	"os"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"github.com/stretchr/testify/require"

	"github.com/livekit/livekit-server/pkg/config"
	testclient "github.com/livekit/livekit-server/test/client"
)

func TestSyncwaveP0AdmissionRevocation(t *testing.T) {
	token := os.Getenv("SYNCWAVE_RTC_P0_JOIN_TOKEN")
	key := os.Getenv("SYNCWAVE_RTC_P0_LIVEKIT_KEY")
	secret := os.Getenv("SYNCWAVE_RTC_P0_LIVEKIT_SECRET")
	require.NotEmpty(t, token, "fixture must issue a real media credential")
	require.NotEmpty(t, key)
	require.NotEmpty(t, secret)
	_, stop := setupSingleNodeTestWithConfig(t.Name(), func(conf *config.Config) {
		conf.Keys = map[string]string{key: secret}
		conf.TokenRevocation.Enabled = false
	})
	defer stop()

	client := createRTCClientWithToken(token, defaultServerPort, testRTCServicePathv1, nil)
	defer client.Stop()
	waitUntilConnected(t, client)
	require.Eventually(t, func() bool { return client.RefreshToken() != "" }, 8*time.Second, 20*time.Millisecond)
	refreshed := client.RefreshToken()
	require.NotEqual(t, token, refreshed, "fixture must exercise a separately issued LiveKit refresh token")
	for _, credential := range []string{token, refreshed} {
		for _, path := range testRTCServicePaths {
			route, params := makeP0JoinQuery(t, path, false)
			require.Equal(t, http.StatusOK, p0ValidationStatus(t, defaultServerPort, route, params, credential))
		}
	}
	fmt.Println("SYNCWAVE_P0_ADMISSION_READY")
	var marker [1]byte
	_, err := io.ReadFull(os.Stdin, marker[:])
	require.NoError(t, err)
	require.Equal(t, byte('1'), marker[0])

	expected := http.StatusForbidden
	if os.Getenv("SYNCWAVE_RTC_P0_MEDIA_FAULT") == "partition" {
		expected = http.StatusServiceUnavailable
	}
	for _, credential := range []struct{ name, token string }{
		{"issued", token}, {"refreshed", refreshed},
	} {
		for _, path := range testRTCServicePaths {
			for _, reconnect := range []bool{false, true} {
				t.Run(fmt.Sprintf("%s/%s/resume=%v", credential.name, path, reconnect), func(t *testing.T) {
					route, params := makeP0JoinQuery(t, path, reconnect)
					uri := fmt.Sprintf("ws://localhost:%d%s?%s", defaultServerPort, route, params)
					headers := make(http.Header)
					testclient.SetAuthorizationToken(headers, credential.token)
					dialer := &websocket.Dialer{HandshakeTimeout: 4 * time.Second}
					conn, response, err := dialer.Dial(uri, headers)
					if conn != nil {
						_ = conn.Close()
					}
					require.NotNil(t, response)
					defer response.Body.Close()
					if response.StatusCode != expected {
						t.Fatalf("P0_ADMISSION_STATUS signal expected=%d actual=%d", expected, response.StatusCode)
					}
					require.Error(t, err)
					require.Equal(t, expected, p0ValidationStatus(t, defaultServerPort, route, params, credential.token), "validate status")
				})
			}
		}
	}
	require.False(t, t.Failed())
	fmt.Println("SYNCWAVE_P0_ADMISSION_REJECTED")
}
