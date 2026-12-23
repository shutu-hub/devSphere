// Included only in the isolated healthy-direct Windows fixture build.
package rtc

import (
	"fmt"
	"net"

	"github.com/livekit/mediatransportutil/pkg/rtcconfig"
	"github.com/livekit/mediatransportutil/pkg/transport"
	"github.com/pion/ice/v4"
)

func installSyncwaveDirectDelayFixture(config *rtcconfig.WebRTCConfig) error {
	if config.UDPMux == nil || config.TCPMuxListener != nil {
		return fmt.Errorf("healthy direct fixture requires an IPv4 loopback UDP mux and no ICE TCP")
	}
	addresses := config.UDPMux.GetListenAddresses()
	if len(addresses) != 1 {
		return fmt.Errorf("healthy direct fixture requires exactly one UDP listen address")
	}
	addr, ok := addresses[0].(*net.UDPAddr)
	if !ok || !addr.IP.Equal(net.IPv4(127, 0, 0, 1)) || addr.Port == 0 {
		return fmt.Errorf("healthy direct fixture requires a fixed IPv4 loopback port")
	}
	// Replace the mux before the server exposes signaling. Preserve the same advertised UDP address.
	if err := config.UDPMux.Close(); err != nil {
		return err
	}
	socket, err := net.ListenUDP("udp4", addr)
	if err != nil {
		return err
	}
	mux := ice.NewUDPMuxDefault(ice.UDPMuxParams{UDPConn: newDirectFixturePacketConn(socket)})
	config.UDPMux = transport.NewMultiPortsUDPMux([]ice.UDPMux{mux}, nil)
	config.SettingEngine.SetICEUDPMux(config.UDPMux)
	fmt.Printf("SYNCWAVE_RTC_DIRECT_DELAY port=%d ingress_ms=%d\n", addr.Port, directFixtureIngressDelay.Milliseconds())
	return nil
}
