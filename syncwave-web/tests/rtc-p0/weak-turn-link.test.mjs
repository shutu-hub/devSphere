import assert from 'node:assert/strict';
import { createSocket } from 'node:dgram';
import { once } from 'node:events';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { startWeakTurnLink, weakTurnProfile } from './weak-turn-link.mjs';

async function endpoint(t) {
  const socket = createSocket('udp4');
  const listening = once(socket, 'listening');
  socket.bind(0, '127.0.0.1');
  await listening;
  t.after(() => new Promise(resolve => socket.close(resolve)));
  return socket;
}

test('the weak link changes the real backend UDP source port while keeping its frontend', async t => {
  const backend = await endpoint(t);
  const client = await endpoint(t);
  const link = await startWeakTurnLink(t, backend.address().port, 41347, 'mapping-test');
  const front = link.port;
  async function upstream(payload) {
    const received = once(backend, 'message', { signal: AbortSignal.timeout(2500) });
    client.send(payload, front, '127.0.0.1');
    const [packet, sender] = await received;
    assert.deepEqual(packet, payload);
    return sender.port;
  }
  const original = await upstream(Buffer.from('original'));
  const switched = await link.rebind();
  const replacement = await upstream(Buffer.from('replacement'));
  assert.equal(link.port, front);
  assert.notEqual(original, replacement);
  assert.deepEqual(switched.changed, [{ fromPort: original, toPort: replacement }]);
});

test('the restricted UDP link applies round-trip timing, seeded loss and a rate limit on real sockets', async t => {
  const backend = await endpoint(t);
  const client = await endpoint(t);
  const link = await startWeakTurnLink(t, backend.address().port, 41347, 'calibration');
  let echo = true;
  let backendPeer;
  backend.on('message', (data, source) => {
    backendPeer = source.port;
    if (echo) backend.send(data, backendPeer, '127.0.0.1');
  });
  const times = [];
  client.on('message', data => {
    if (data.length === 8) times.push(performance.now() - data.readDoubleLE());
  });
  for (let index = 0; index < 200; index++) {
    const data = Buffer.alloc(8);
    data.writeDoubleLE(performance.now());
    client.send(data, link.port, '127.0.0.1');
    await delay(8);
  }
  await delay(300);
  const latency = times.toSorted((a, b) => a - b);
  const median = latency[Math.floor(latency.length / 2)];
  const latencyProof = link.snapshot();
  console.log(`rtc_weak_turn_calibration_rtt=${JSON.stringify({ sent: 200, echoes: latency.length,
    medianMs: median, minMs: latency.at(0), maxMs: latency.at(-1), links: latencyProof })}`);
  assert.ok(median >= 135 && median <= 170, `measured RTT median was ${median} ms`);
  assert.ok(latency.at(-1) - latency.at(0) >= 30, 'actual delivery must show variable propagation time');
  assert.ok(latencyProof.upload.randomDrops > 0 && latencyProof.download.randomDrops > 0, 'loss must be applied in both directions');
  assert.equal(latencyProof.upload.overflowDrops + latencyProof.download.overflowDrops, 0);
  assert.equal(latency.length, latencyProof.download.forwarded);
  assert.ok(backendPeer > 0);
  echo = false;

  const payload = Buffer.alloc(1200);
  for (const [direction, send] of [
    ['upload', () => client.send(payload, link.port, '127.0.0.1')],
    ['download', () => backend.send(payload, backendPeer, '127.0.0.1')],
  ]) {
    const pump = setInterval(() => { for (let packet = 0; packet < 6; packet++) send(); }, 4);
    let observed;
    try {
      await delay(450);
      const started = performance.now();
      const before = link.snapshot()[direction];
      await delay(2500);
      const after = link.snapshot()[direction];
      const elapsedMs = performance.now() - started;
      const packets = after.forwarded - before.forwarded;
      const receivedBytes = after.forwardedBytes - before.forwardedBytes;
      observed = { direction, packets, elapsedMs, bitsPerSecond: (receivedBytes + 28 * packets) * 8000 / elapsedMs,
        dropped: after.overflowDrops - before.overflowDrops, accepted: after.packets - before.packets };
    } finally { clearInterval(pump); }
    console.log(`rtc_weak_turn_calibration_rate=${JSON.stringify(observed)}`);
    assert.ok(observed.accepted > observed.packets && observed.dropped > 0, 'load must saturate the configured link');
    assert.ok(observed.bitsPerSecond > weakTurnProfile.bitsPerSecond * 0.9 && observed.bitsPerSecond < weakTurnProfile.bitsPerSecond * 1.1,
      `measured ${direction} rate was ${observed.bitsPerSecond} bit/s`);
    await delay(300);
  }
});
