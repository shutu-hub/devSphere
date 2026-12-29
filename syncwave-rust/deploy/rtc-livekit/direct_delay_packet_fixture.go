// Included only in the isolated healthy-direct Windows fixture build.
package rtc

import (
	"fmt"
	"net"
	"os"
	"runtime"
	"sync"
	"time"
)

const directFixtureIngressDelay = 33 * time.Millisecond
const directFixtureWakeLead = 2 * time.Millisecond
const directFixtureQueueCapacity = 512

type directFixtureDatagram struct {
	payload []byte
	from    net.Addr
	due     time.Time
	err     error
}

type directFixturePacketConn struct {
	net.PacketConn
	queue  chan directFixtureDatagram
	closed chan struct{}
	stop   sync.Once
}

func newDirectFixturePacketConn(socket net.PacketConn) *directFixturePacketConn {
	c := &directFixturePacketConn{
		PacketConn: socket,
		queue:      make(chan directFixtureDatagram, directFixtureQueueCapacity),
		closed:     make(chan struct{}),
	}
	go c.collect()
	return c
}

func (c *directFixturePacketConn) collect() {
	defer close(c.queue)
	buf := make([]byte, 65536)
	for {
		n, from, err := c.PacketConn.ReadFrom(buf)
		item := directFixtureDatagram{from: from, err: err}
		if err == nil {
			item.due = time.Now().Add(directFixtureIngressDelay)
			item.payload = append([]byte(nil), buf[:n]...)
		}
		select {
		case <-c.closed:
			return
		case c.queue <- item:
		default:
			fmt.Fprintln(os.Stderr, "SYNCWAVE_RTC_DIRECT_DELAY_ERROR ingress_queue_full")
			_ = c.Close()
			return
		}
		if err != nil {
			return
		}
	}
}

func (c *directFixturePacketConn) ReadFrom(dst []byte) (int, net.Addr, error) {
	select {
	case <-c.closed:
		return 0, nil, net.ErrClosed
	case item, ok := <-c.queue:
		if !ok {
			return 0, nil, net.ErrClosed
		}
		if item.err != nil {
			return 0, nil, item.err
		}
		if remaining := time.Until(item.due) - directFixtureWakeLead; remaining > 0 {
			timer := time.NewTimer(remaining)
			defer timer.Stop()
			select {
			case <-c.closed:
				return 0, nil, net.ErrClosed
			case <-timer.C:
			}
		}
		// Wake shortly before the propagation deadline. Windows timer dispatch
		// can wake late; yield in the final interval without releasing early.
		for time.Now().Before(item.due) {
			select {
			case <-c.closed:
				return 0, nil, net.ErrClosed
			default:
				runtime.Gosched()
			}
		}
		select {
		case <-c.closed:
			return 0, nil, net.ErrClosed
		default:
			return copy(dst, item.payload), item.from, nil
		}
	}
}

func (c *directFixturePacketConn) Close() error {
	var err error
	c.stop.Do(func() {
		close(c.closed)
		err = c.PacketConn.Close()
	})
	return err
}
