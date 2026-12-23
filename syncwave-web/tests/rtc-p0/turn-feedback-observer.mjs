// TURN/UDP frames on the fixture socket contain an SRTP or SRTCP datagram.
// Inspect only clear headers and the negotiated transport sequence extension.
function mediaFromTurn(packet) {
  if (packet.length < 4) return null;
  if (packet[0] >> 6 === 1) {
    const end = 4 + packet.readUInt16BE(2);
    return end <= packet.length ? packet.subarray(4, end) : null;
  }
  if (packet.length < 20 || packet.readUInt32BE(4) !== 0x2112a442 ||
      ![0x0016, 0x0017].includes(packet.readUInt16BE(0))) return null;
  const end = Math.min(packet.length, 20 + packet.readUInt16BE(2));
  for (let offset = 20; offset + 4 <= end;) {
    const type = packet.readUInt16BE(offset);
    const length = packet.readUInt16BE(offset + 2);
    const value = offset + 4;
    if (value + length > end) return null;
    if (type === 0x0013) return packet.subarray(value, value + length);
    offset = value + ((length + 3) & ~3);
  }
  return null;
}

function transportSequence(packet, ids) {
  if (!ids.size || !(packet[0] & 16)) return null;
  let offset = 12 + (packet[0] & 15) * 4;
  if (offset + 4 > packet.length) return null;
  const format = packet.readUInt16BE(offset);
  const end = offset + 4 + packet.readUInt16BE(offset + 2) * 4;
  if (end > packet.length) return null;
  offset += 4;
  while (offset < end) {
    const tag = packet[offset++];
    if (tag === 0) continue;
    let extension;
    let length;
    if (format === 0xbede) {
      extension = tag >> 4;
      if (extension === 15) return null;
      length = (tag & 15) + 1;
    } else if ((format & 0xfff0) === 0x1000 && offset < end) {
      extension = tag;
      length = packet[offset++];
    } else {
      return null;
    }
    if (offset + length > end) return null;
    if (ids.has(extension) && length === 2) return packet.readUInt16BE(offset);
    offset += length;
  }
  return null;
}

export function turnFeedbackObserver() {
  const direction = () => ({ last: null, numbered: 0, sequenceChanges: 0, twcc: 0, senderReports: 0, receiverReports: 0 });
  let ids;
  let stats;
  let watchedSsrc;
  const frames = new Map();
  const streams = new Map();
  function tracePacket(side, stage, media) {
    const key = `${side}/${stage}/${media.readUInt32BE(8)}/${media[1] & 127}`;
    let stream = streams.get(key);
    const sn = media.readUInt16BE(2);
    if (!stream) {
      if (streams.size >= 64) return;
      stream = { first: sn, lower: 0, upper: 0, markers: 0, duplicates: 0, outOfOrder: 0, seen: new Set(), limited: false };
      streams.set(key, stream);
    }
    if (stream.seen.size >= 2048) {
      stream.limited = true;
      return;
    }
    const offset = ((sn - stream.first + 32768) & 65535) - 32768;
    if (stream.seen.has(offset)) {
      stream.duplicates++;
      return;
    }
    if (offset < stream.upper) stream.outOfOrder++;
    stream.lower = Math.min(stream.lower, offset);
    stream.upper = Math.max(stream.upper, offset);
    stream.seen.add(offset);
    if (media[1] & 128) stream.markers++;
  }
  return {
    start(extensions) { ids = new Set(extensions); streams.clear(); stats = { upload: direction(), download: direction() }; },
    observe(side, packet, stage = 'delivered') {
      if (!stats) return;
      const media = mediaFromTurn(packet);
      if (!media || media.length < 8 || media[0] >> 6 !== 2) return;
      const counter = stats[side];
      if (media[1] >= 192 && media[1] <= 223) {
        if (stage !== 'delivered') return;
        if (media[1] === 205 && (media[0] & 31) === 15) counter.twcc++;
        if (media[1] === 200) counter.senderReports++;
        if (media[1] === 201) counter.receiverReports++;
        return;
      }
      if (media.length < 12) return;
      if (side === 'download' && watchedSsrc === media.readUInt32BE(8)) {
        const timestamp = media.readUInt32BE(4);
        let frame = frames.get(timestamp);
        if (!frame && frames.size < 512) {
          frame = { timestamp, offeredPackets: 0, deliveredPackets: 0 };
          frames.set(timestamp, frame);
        }
        if (frame) {
          const at = Date.now();
          frame[`${stage}At`] ??= at;
          frame[`${stage}Packets`]++;
          if (media[1] & 128) frame[`${stage}MarkerAt`] ??= at;
        }
      }
      tracePacket(side, stage, media);
      if (stage !== 'delivered') return;
      const seq = transportSequence(media, ids);
      if (seq === null) return;
      counter.numbered++;
      if (counter.last !== null && counter.last !== seq) counter.sequenceChanges++;
      counter.last = seq;
    },
    watchFrames(ssrc) { watchedSsrc = ssrc; frames.clear(); },
    frames() { return [...frames.values()]; },
    stream(side, ssrc, payloadType) {
      return Object.fromEntries(['offered', 'delivered'].map(stage => {
        const item = streams.get(`${side}/${stage}/${ssrc}/${payloadType}`);
        if (!item) return [stage, null];
        return [stage, { packets: item.seen.size, markers: item.markers, duplicates: item.duplicates,
          outOfOrder: item.outOfOrder, holes: item.upper - item.lower + 1 - item.seen.size, limited: item.limited }];
      }));
    },
    snapshot() { return { upload: { ...stats.upload }, download: { ...stats.download } }; },
  };
}
