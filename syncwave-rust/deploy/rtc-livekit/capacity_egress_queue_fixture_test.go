package pacer

import (
	"reflect"
	"testing"

	"github.com/livekit/protocol/logger"
	"github.com/livekit/protocol/utils/mono"
	"github.com/pion/rtp"
)

type syncwaveFixtureQueueWriter struct{ sequences []uint16 }

func (*syncwaveFixtureQueueWriter) Write(packet []byte) (int, error) { return len(packet), nil }

func (w *syncwaveFixtureQueueWriter) WriteRTP(header *rtp.Header, payload []byte) (int, error) {
	w.sequences = append(w.sequences, header.SequenceNumber)
	return len(payload), nil
}

func TestSyncwaveFixtureEgressQueueLimitAndStop(t *testing.T) {
	q := &syncwaveFixtureEgressQueue{
		packets: make(chan syncwaveFixtureQueuedPacket, syncwaveFixtureQueueCapacity),
	}
	before := SyncwaveFixtureEgressSnapshot()
	for range syncwaveFixtureQueueCapacity + 1 {
		q.Enqueue(PacketFactory.Get().(*Packet))
	}
	if len(q.packets) != syncwaveFixtureQueueCapacity {
		t.Fatalf("queued %d packets", len(q.packets))
	}
	q.Stop()
	q.Stop()
	q.Enqueue(PacketFactory.Get().(*Packet))
	q.run()
	after := SyncwaveFixtureEgressSnapshot()
	if after.Accepted-before.Accepted != syncwaveFixtureQueueCapacity || after.Full-before.Full != 1 ||
		after.Closed-before.Closed != syncwaveFixtureQueueCapacity+1 || after.Sent != before.Sent {
		t.Fatalf("incorrect capacity or shutdown counters: before=%+v after=%+v", before, after)
	}
}

func TestSyncwaveFixtureEgressSkipsExpiredAndPreservesOrder(t *testing.T) {
	q := &syncwaveFixtureEgressQueue{
		Base:    NewBase(logger.GetLogger(), nil),
		packets: make(chan syncwaveFixtureQueuedPacket, 3),
	}
	writer := &syncwaveFixtureQueueWriter{}
	before := SyncwaveFixtureEgressSnapshot()
	for sequence, enqueuedAt := range []int64{
		mono.UnixNano() - int64(syncwaveFixtureQueueMaxAge)*2,
		mono.UnixNano(),
		mono.UnixNano(),
	} {
		packet := PacketFactory.Get().(*Packet)
		packet.Header = &rtp.Header{SequenceNumber: uint16(sequence)}
		packet.WriteStream = writer
		q.packets <- syncwaveFixtureQueuedPacket{packet: packet, queuedAt: enqueuedAt}
	}
	close(q.packets)
	q.run()
	after := SyncwaveFixtureEgressSnapshot()
	if !reflect.DeepEqual(writer.sequences, []uint16{1, 2}) || after.Expired-before.Expired != 1 ||
		after.Sent-before.Sent != 2 {
		t.Fatalf("writes %v, before=%+v after=%+v", writer.sequences, before, after)
	}
}
