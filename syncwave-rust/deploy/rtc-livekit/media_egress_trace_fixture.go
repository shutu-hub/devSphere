// Included only in the isolated media egress trace build.
package rtc

import (
	"encoding/binary"
	"fmt"
	"net"
	"sync/atomic"
	"time"

	"github.com/livekit/mediatransportutil/pkg/rtcconfig"
	"github.com/livekit/mediatransportutil/pkg/transport"
	"github.com/pion/ice/v4"
)

const maxEgressTracePackets = 100_000

type fixtureEgressSocket struct {
	net.PacketConn
	port    int
	packets atomic.Uint64
}

func (socket *fixtureEgressSocket) WriteTo(packet []byte, remote net.Addr) (int, error) {
	n, err := socket.PacketConn.WriteTo(packet, remote)
	if err != nil || n != len(packet) || n < 12 || packet[0]>>6 != 2 ||
		(packet[1] >= 192 && packet[1] <= 223) {
		return n, err
	}
	at := time.Now().UnixMicro()
	switch count := socket.packets.Add(1); {
	case count <= maxEgressTracePackets:
		fmt.Printf("SYNCWAVE_GO_RTP_EGRESS at_us=%d port=%d ssrc=%d pt=%d\n",
			at, socket.port, binary.BigEndian.Uint32(packet[8:12]), packet[1]&127)
	case count == maxEgressTracePackets+1:
		fmt.Printf("SYNCWAVE_GO_RTP_EGRESS_LIMIT port=%d\n", socket.port)
	}
	return n, err
}

func installSyncwaveEgressTrace(config *rtcconfig.WebRTCConfig) error {
	if config.UDPMux == nil || config.TCPMuxListener != nil {
		return fmt.Errorf("egress trace requires a loopback UDP mux and no ICE TCP")
	}
	addresses := config.UDPMux.GetListenAddresses()
	if len(addresses) != 1 {
		return fmt.Errorf("egress trace requires exactly one UDP listen address")
	}
	addr, ok := addresses[0].(*net.UDPAddr)
	if !ok || !addr.IP.Equal(net.IPv4(127, 0, 0, 1)) || addr.Port == 0 {
		return fmt.Errorf("egress trace requires a fixed IPv4 loopback port")
	}
	if err := config.UDPMux.Close(); err != nil {
		return err
	}
	udp, err := net.ListenUDP("udp4", addr)
	if err != nil {
		return err
	}
	socket := &fixtureEgressSocket{PacketConn: udp, port: addr.Port}
	mux := ice.NewUDPMuxDefault(ice.UDPMuxParams{UDPConn: socket})
	config.UDPMux = transport.NewMultiPortsUDPMux([]ice.UDPMux{mux}, nil)
	config.SettingEngine.SetICEUDPMux(config.UDPMux)
	fmt.Printf("SYNCWAVE_GO_RTP_EGRESS_READY port=%d\n", addr.Port)
	return nil
}
