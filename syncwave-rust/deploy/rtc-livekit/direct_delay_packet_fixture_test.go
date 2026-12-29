package rtc

import (
	"errors"
	"net"
	"slices"
	"testing"
	"time"
)

func TestDirectFixtureDelaysRealUDPWithoutSerializingABurst(t *testing.T) {
	udp, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	fixture := newDirectFixturePacketConn(udp)
	t.Cleanup(func() { _ = fixture.Close() })
	peer, err := net.Dial("udp4", udp.LocalAddr().String())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = peer.Close() })
	if err := udp.SetReadDeadline(time.Now().Add(time.Second)); err != nil {
		t.Fatal(err)
	}
	started := time.Now()
	for sequence := byte(1); sequence <= 6; sequence++ {
		if _, err := peer.Write([]byte{sequence}); err != nil {
			t.Fatal(err)
		}
	}
	var first time.Time
	for sequence := byte(1); sequence <= 6; sequence++ {
		var output [16]byte
		n, addr, err := fixture.ReadFrom(output[:])
		if err != nil || n != 1 || output[0] != sequence || addr.String() != peer.LocalAddr().String() {
			t.Fatalf("invalid forwarded datagram sequence=%d length=%d address=%v error=%v", sequence, n, addr, err)
		}
		if sequence == 1 {
			first = time.Now()
			if first.Sub(started) < directFixtureIngressDelay {
				t.Fatalf("first datagram was delivered too early: %s", first.Sub(started))
			}
		}
	}
	if gap := time.Since(first); gap >= 2*directFixtureIngressDelay {
		t.Fatalf("burst was serialized across independent delays: %s", gap)
	}
}

func TestDirectFixtureCalibratesRealUDPRoundTrip(t *testing.T) {
	udp, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	fixture := newDirectFixturePacketConn(udp)
	t.Cleanup(func() { _ = fixture.Close() })
	go func() {
		var packet [16]byte
		for {
			n, addr, err := fixture.ReadFrom(packet[:])
			if err != nil {
				return
			}
			if _, err := fixture.WriteTo(packet[:n], addr); err != nil {
				return
			}
		}
	}()
	peer, err := net.Dial("udp4", udp.LocalAddr().String())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = peer.Close() })
	if err := peer.SetDeadline(time.Now().Add(12 * time.Second)); err != nil {
		t.Fatal(err)
	}
	const bursts = 180
	const burstSize = 5
	durations := make([]time.Duration, 0, bursts*burstSize)
	for burst := range bursts {
		started := time.Now()
		for number := range burstSize {
			if _, err := peer.Write([]byte{byte(burst), byte(number)}); err != nil {
				t.Fatal(err)
			}
		}
		for number := range burstSize {
			var packet [16]byte
			n, err := peer.Read(packet[:])
			if err != nil || n != 2 || packet[0] != byte(burst) || packet[1] != byte(number) {
				t.Fatalf("unexpected echo burst=%d packet=%d data=%v err=%v", burst, number, packet[:n], err)
			}
			durations = append(durations, time.Since(started))
		}
	}
	slices.Sort(durations)
	minimum := durations[0]
	p99 := durations[len(durations)*99/100-1]
	maximum := durations[len(durations)-1]
	t.Logf("real UDP echoes=%d min=%s p99=%s max=%s", len(durations), minimum, p99, maximum)
	if minimum < directFixtureIngressDelay || maximum > 50*time.Millisecond {
		t.Fatalf("echo RTT outside healthy window: min=%s max=%s", minimum, maximum)
	}
}

func TestDirectFixtureCloseInterruptsPendingRead(t *testing.T) {
	udp, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	fixture := newDirectFixturePacketConn(udp)
	result := make(chan error, 1)
	go func() {
		_, _, err := fixture.ReadFrom(make([]byte, 1200))
		result <- err
	}()
	if err := fixture.Close(); err != nil {
		t.Fatal(err)
	}
	select {
	case err := <-result:
		if !errors.Is(err, net.ErrClosed) {
			t.Fatalf("read returned %v", err)
		}
	case <-time.After(time.Second):
		t.Fatal("close left a receiver blocked")
	}
}
