import assert from 'node:assert/strict';
import { createSocket } from 'node:dgram';

const loopback = '127.0.0.1';
const candidateFields = /^(candidate:\S+\s+\d+\s+udp\s+\d+\s+)127\.0\.0\.1\s+(\d+)(\s+typ host(?:\s|$))/i;

export async function directRtxProxy() {
  const socket = createSocket('udp4');
  let browserPort;
  let nodePort;
  let loss;
  let wireError;
  await new Promise((resolve, reject) => {
    socket.once('error', reject);
    socket.bind(0, loopback, () => { socket.off('error', reject); resolve(); });
  });
  socket.on('error', error => { wireError = error; });
  const port = socket.address().port;

  function rewriteCandidate(candidate) {
    return candidate.replace(candidateFields, (_match, prefix, original, suffix) => {
      const destination = Number(original);
      assert.ok(destination > 0 && destination <= 65535 && destination !== port);
      assert.ok(nodePort === undefined || nodePort === destination, 'the loss fixture uses one fixed outbound node socket');
      nodePort = destination;
      return `${prefix}${loopback} ${port}${suffix}`;
    });
  }

  function drop(message, direction) {
    if (loss?.direction === direction && message.length >= 12 && message[0] >> 6 === 2 && !(message[1] >= 192 && message[1] <= 223)) {
      const ssrc = message.readUInt32BE(8);
      const payloadType = message[1] & 127;
      if (ssrc === loss.primary && payloadType === loss.primaryPt) {
        loss.lastMediaAt = Date.now();
        if (loss.dropped === null) {
          loss.dropped = { sequence: message.readUInt16BE(2), timestamp: message.readUInt32BE(4) };
          return true;
        }
      } else if (ssrc === loss.rtx && payloadType === loss.rtxPt) {
        loss.lastMediaAt = Date.now();
        if (loss.dropped?.timestamp === message.readUInt32BE(4)) {
          loss.repairs++;
          if (loss.dropFirstRepair && loss.repairs <= 2) {
            loss.repairAttempts.push({ sequence: message.readUInt16BE(2), at: performance.now() });
            if (loss.repairs === 1) return true;
          }
          if (loss.holdRepairs) return true;
        }
      }
    }
    return false;
  }

  socket.on('message', (message, source) => {
    if (!nodePort || source.address !== loopback) return;
    if (source.port !== nodePort) {
      if (browserPort !== undefined && source.port !== browserPort) return;
      browserPort = source.port;
      if (!drop(message, 'uplink')) socket.send(message, nodePort, loopback);
      return;
    }
    if (browserPort !== undefined && !drop(message, 'downlink')) socket.send(message, browserPort, loopback);
  });

  return {
    rewriteCandidate,
    rewriteSdp(sdp) { return sdp.replace(/^a=(candidate:[^\r\n]+)/gm, (_match, candidate) => `a=${rewriteCandidate(candidate)}`); },
    arm(format, { holdRepairs = false, direction = 'downlink', dropFirstRepair = false } = {}) {
      assert.ok(nodePort && browserPort, 'the real ICE path must have used the proxy before arming loss');
      loss = { ...format, holdRepairs, direction, dropFirstRepair, repairAttempts: [], dropped: null, repairs: 0, lastMediaAt: null };
    },
    snapshot() { if (wireError) throw wireError; return { ...loss, port }; },
    close() { return new Promise(resolve => socket.close(resolve)); },
  };
}
