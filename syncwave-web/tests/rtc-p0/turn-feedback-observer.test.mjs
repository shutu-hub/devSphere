import assert from 'node:assert/strict';
import { test } from 'node:test';
import { turnFeedbackObserver } from './turn-feedback-observer.mjs';

function channelData(media) {
  const header = Buffer.from([0x40, 0, 0, media.length]);
  return Buffer.concat([header, media]);
}

test('reads relay transport headers and rejects a truncated extension', () => {
  const observer = turnFeedbackObserver();
  observer.start([3, 7]);
  const oneByte = Buffer.from([0x90, 96, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xbe, 0xde, 0, 1, 0x31, 0xff, 0xff, 0]);
  const twoByte = Buffer.from([0x90, 96, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10, 0, 0, 1, 7, 2, 0, 0]);
  observer.observe('download', channelData(oneByte));
  observer.observe('download', channelData(twoByte));
  observer.observe('download', channelData(twoByte.subarray(0, 19)));
  const feedback = Buffer.from([0x8f, 205, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
  const stun = Buffer.alloc(24);
  stun.writeUInt16BE(0x0017, 0);
  stun.writeUInt16BE(16, 2);
  stun.writeUInt32BE(0x2112a442, 4);
  stun.writeUInt16BE(0x0013, 20);
  stun.writeUInt16BE(12, 22);
  observer.observe('upload', Buffer.concat([stun, feedback]));
  assert.deepEqual(observer.snapshot(), {
    download: { last: 0, numbered: 2, sequenceChanges: 1, twcc: 0, senderReports: 0, receiverReports: 0 },
    upload: { last: null, numbered: 0, sequenceChanges: 0, twcc: 1, senderReports: 0, receiverReports: 0 },
  });
});

test('reports primary sequence gaps across wrap separately from link delivery', () => {
  const observer = turnFeedbackObserver();
  observer.start([]);
  for (const [sequence, delivered] of [[65535, true], [1, true], [0, false], [1, false]]) {
    const packet = Buffer.alloc(12);
    packet[0] = 0x80;
    packet[1] = 0xe0;
    packet.writeUInt16BE(sequence, 2);
    packet.writeUInt32BE(17, 8);
    observer.observe('upload', channelData(packet), 'offered');
    if (delivered) observer.observe('upload', channelData(packet), 'delivered');
  }
  assert.deepEqual(observer.stream('upload', 17, 96), {
    offered: { packets: 3, markers: 3, duplicates: 1, outOfOrder: 1, holes: 0, limited: false },
    delivered: { packets: 2, markers: 2, duplicates: 0, outOfOrder: 0, holes: 1, limited: false },
  });
});

test('records relay delivery separately from offer for a watched frame', () => {
  const observer = turnFeedbackObserver();
  observer.start([]);
  observer.watchFrames(17);
  const media = Buffer.alloc(12);
  media[0] = 0x80;
  media[1] = 96;
  media.writeUInt32BE(445, 4);
  media.writeUInt32BE(17, 8);
  observer.observe('download', channelData(media), 'offered');
  media[1] |= 128;
  observer.observe('download', channelData(media), 'offered');
  const [frame] = observer.frames();
  assert.equal(frame.timestamp, 445);
  assert.equal(frame.offeredPackets, 2);
  assert.equal(frame.deliveredPackets, 0);
  observer.observe('download', channelData(media), 'delivered');
  assert.equal(frame.deliveredPackets, 1);
  assert.ok(frame.deliveredMarkerAt >= frame.offeredMarkerAt);
  observer.watchFrames(99);
  observer.observe('download', channelData(media), 'offered');
  assert.deepEqual(observer.frames(), []);
});
