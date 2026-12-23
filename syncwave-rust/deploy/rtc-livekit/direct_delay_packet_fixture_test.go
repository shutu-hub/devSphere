package rtc

import (
	"errors"
	"net"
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
