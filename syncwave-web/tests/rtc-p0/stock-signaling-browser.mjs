import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { createServer, request } from 'node:http';
import { createRequire } from 'node:module';
import { createInterface } from 'node:readline';
import { chromium } from 'playwright';

const endpoint = process.env.SYNCWAVE_RTC_R0_BROWSER_URL;
const executablePath = process.env.SYNCWAVE_RTC_R0_CHROMIUM;
const roomName = process.env.SYNCWAVE_RTC_R0_SIGNAL_ROOM;
const publisherToken = process.env.SYNCWAVE_RTC_R0_SIGNAL_PUBLISHER;
const subscriberToken = process.env.SYNCWAVE_RTC_R0_SIGNAL_SUBSCRIBER;
const adminToken = process.env.SYNCWAVE_RTC_R0_SIGNAL_ADMIN;
const restartNode = process.env.SYNCWAVE_RTC_R0_RESTART_NODE === 'true';
const wrongNode = process.env.SYNCWAVE_RTC_R0_WRONG_NODE;
const legacySignaling = process.env.SYNCWAVE_RTC_R0_LEGACY_SIGNAL === 'true';
const expectedPath = legacySignaling ? '/rtc' : '/rtc/v1';
assert.ok(/^ws:\/\/127\.0\.0\.1:\d+$/.test(endpoint) && executablePath && publisherToken && subscriberToken);
assert.ok(restartNode ? /^http:\/\/127\.0\.0\.1:\d+$/.test(wrongNode) : roomName && adminToken);

// Retain only wire field numbers and, for Leave, the reason and action.
function wireTags(message) {
  if (typeof message === 'string') return [];
  const bytes = new Uint8Array(message);
  const tags = [];
  let offset = 0;
  function varint() {
    let value = 0;
    for (let shift = 0; shift < 35 && offset < bytes.length; shift += 7) {
      const byte = bytes[offset++];
      value += (byte & 127) * 2 ** shift;
      if (!(byte & 128)) return value;
    }
    throw new Error('unexpected protobuf field header');
  }
  while (offset < bytes.length) {
    const header = varint();
    tags.push(Math.floor(header / 8));
    switch (header & 7) {
      case 0: {
        while (offset < bytes.length && bytes[offset++] & 128) { /* skip scalar */ }
        break;
      }
      case 1: offset += 8; break;
      case 2: { const length = varint(); offset += length; break; }
      case 5: offset += 4; break;
      default: throw new Error('unexpected protobuf wire type');
    }
  }
  assert.equal(offset, bytes.length, 'valid protobuf frame boundary');
  return tags;
}

async function within(label, check, timeMs = 9000) {
  for (const deadline = performance.now() + timeMs; performance.now() < deadline;) {
    const result = await check();
    if (result) return result;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  throw new Error(`timed out during ${label}`);
}

async function restartFixtureNode() {
  const input = createInterface({ input: process.stdin, crlfDelay: Infinity });
  try {
    const reply = input[Symbol.asyncIterator]().next();
    console.log('R0_SIGNAL_RESTART_NODE');
    const { value } = await reply;
    assert.equal(value, 'R0_SIGNAL_NODE_READY');
  } finally {
    input.close();
    process.stdin.pause();
  }
}

function upgradeStatus(url, authorization) {
  return new Promise((resolve, reject) => {
    const upgrade = request(url, {
      headers: {
        ...authorization,
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': randomBytes(16).toString('base64'),
      },
      signal: AbortSignal.timeout(4000),
    }, reply => {
      reply.resume();
      resolve(reply.statusCode);
    });
    upgrade.once('upgrade', (reply, socket) => {
      socket.destroy();
      resolve(reply.statusCode);
    });
    upgrade.once('error', reject);
    upgrade.end();
  });
}

const fixture = createServer((_request, response) => {
  response.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
  response.end('<!doctype html><title>Stock signaling reference</title>');
});
await new Promise((resolve, reject) => {
  fixture.once('error', reject);
  fixture.listen(0, '127.0.0.1', resolve);
});
const require = createRequire(import.meta.url);
const sdkRequire = createRequire(require.resolve('livekit-client'));
const { ClientInfo, DisconnectReason, JoinRequest, LeaveRequest_Action, SignalResponse, WrappedJoinRequest } = sdkRequire('@livekit/protocol');
let browser;
let phase = 'startup';
try {
  if (restartNode) {
    phase = 'protected admission';
    const joinRequest = new JoinRequest({ clientInfo: new ClientInfo({ protocol: 20 }) }).toBinary();
    const encoded = Buffer.from(new WrappedJoinRequest({ joinRequest }).toBinary()).toString('base64')
      .replaceAll('+', '-').replaceAll('/', '_');
    const query = legacySignaling ? '' : `?${new URLSearchParams({ join_request: encoded })}`;
    const correctNode = endpoint.replace('ws:', 'http:');
    const verify = async (origin, headers, expected) => {
      const validation = await fetch(`${origin}${expectedPath}/validate${query}`, {
        headers, signal: AbortSignal.timeout(4000),
      });
      assert.equal(validation.status, expected);
      const body = await validation.text();
      if (expected === 200) assert.equal(body.trim(), 'success');
      else assert.equal(await upgradeStatus(`${origin}${expectedPath}${query}`, headers), expected);
    };
    for (const token of [publisherToken, subscriberToken]) {
      const headers = { Authorization: `Bearer ${token}` };
      await verify(correctNode, headers, 200);
      await verify(wrongNode, headers, 403);
    }
    await verify(correctNode, {}, 401);
    console.log(`R0_SIGNAL_PROTECTED_VALIDATE path=${expectedPath} both_seats=200 wrong_node_validate_and_upgrade=403 missing_token_validate_and_upgrade=401`);
  }
  phase = 'browser launch';
  browser = await chromium.launch({ executablePath, timeout: 8000, args: [
    '--allow-loopback-in-peer-connection', '--autoplay-policy=no-user-gesture-required',
  ] });
  const publisher = await browser.newPage();
  const subscriber = await browser.newPage();
  const publisherSockets = [];
  let holdDial;
  const signalRoute = /\/rtc(?:\/v1)?(?:\?|$)/;
  if (restartNode) {
    await subscriber.routeWebSocket(signalRoute, async client => {
      if (holdDial) await holdDial;
      client.connectToServer();
    });
  }
  await publisher.routeWebSocket(signalRoute, async client => {
    if (holdDial) await holdDial;
    const server = client.connectToServer();
    const record = { route: new URL(client.url()).pathname, client, server, incoming: [], outgoing: [], order: [] };
    publisherSockets.push(record);
    server.onMessage(message => {
      const tags = wireTags(message);
      if (tags.includes(8) && !record.leave) {
        const { reason, action } = SignalResponse.fromBinary(new Uint8Array(message)).message.value;
        record.leave = { reason, action };
      }
      record.incoming.push(tags);
      record.order.push({ side: 'server', tags });
      client.send(message);
    });
    client.onMessage(message => {
      const tags = wireTags(message);
      record.outgoing.push(tags);
      record.order.push({ side: 'client', tags });
      server.send(message);
    });
  });

  async function join(page, token, publish) {
    await page.goto(`http://127.0.0.1:${fixture.address().port}/`, { timeout: 5000 });
    await page.addScriptTag({ path: require.resolve('livekit-client') });
    return page.evaluate(async ({ endpoint, token, publish, legacySignaling }) => {
      const { Room, RoomEvent, Track } = window.LivekitClient;
      const room = new Room({ singlePeerConnection: !legacySignaling });
      const events = [];
      const incoming = new Map();
      const context = new AudioContext({ sampleRate: 48000 });
      const silentOutput = context.createGain();
      silentOutput.gain.value = 0;
      silentOutput.connect(context.destination);
      await context.resume();
      room.on(RoomEvent.TrackSubscribed, track => {
        if (track.kind !== 'audio') return;
        const element = track.attach();
        element.autoplay = true;
        element.volume = 0;
        document.body.append(element);
        const source = context.createMediaStreamSource(new MediaStream([track.mediaStreamTrack]));
        const analyser = context.createAnalyser();
        analyser.fftSize = 4096;
        source.connect(analyser).connect(silentOutput);
        incoming.set(track, { element, source, analyser });
        void element.play().catch(() => {});
      });
      room.on(RoomEvent.TrackUnsubscribed, track => {
        const playback = incoming.get(track);
        if (playback) {
          playback.source.disconnect();
          playback.analyser.disconnect();
          playback.element.remove();
        }
        incoming.delete(track);
      });
      for (const event of [RoomEvent.SignalReconnecting, RoomEvent.Reconnecting, RoomEvent.Reconnected]) {
        room.on(event, () => events.push(event));
      }
      try {
        await room.connect(endpoint, token, { rtcConfig: { iceServers: [] }, websocketTimeout: 5000, peerConnectionTimeout: 5000 });
      } catch (error) {
        // ConnectionError messages may contain endpoint query data. Keep only the SDK enum values.
        throw new Error(`SDK_CONNECT name=${error.name} code=${Number(error.code)} reason=${Number(error.reason)} status=${Number(error.status)}`);
      }
      if (publish) {
        const signal = context.createOscillator();
        signal.frequency.value = 440;
        const sink = context.createMediaStreamDestination();
        signal.connect(sink);
        signal.start();
        try {
          await room.localParticipant.publishTrack(sink.stream.getAudioTracks()[0], { source: Track.Source.Microphone });
        } catch (error) {
          throw new Error(`SDK_PUBLISH name=${error.name} code=${Number(error.code)}`);
        }
      }
      window.signalProof = { room, events, incoming, context };
      return { sid: room.localParticipant.sid, version: window.LivekitClient.version };
    }, { endpoint, token, publish, legacySignaling });
  }

  const connectionState = page => page.evaluate(() => ({
    sid: window.signalProof.room.localParticipant.sid,
    events: [...window.signalProof.events],
    state: window.signalProof.room.state,
  }));
  const audioSample = () => subscriber.evaluate(async () => {
    for (const [track, { element, analyser }] of window.signalProof.incoming) {
      if (element.paused || element.currentTime <= 0) continue;
      const values = new Float32Array(analyser.frequencyBinCount);
      analyser.getFloatFrequencyData(values);
      const tone = values[Math.round(440 * analyser.fftSize / window.signalProof.context.sampleRate)];
      if (!(tone > -65)) continue;
      const stats = await track.getRTCStatsReport();
      for (const report of stats?.values() ?? []) {
        if (report.type === 'inbound-rtp' && report.kind === 'audio' && report.packetsReceived > 0 &&
            report.totalSamplesReceived > (report.concealedSamples ?? 0)) {
          return { id: report.id, samples: report.totalSamplesReceived };
        }
      }
    }
    return null;
  });

  phase = 'initial subscriber join';
  const initialSubscriber = await join(subscriber, subscriberToken, false);
  phase = 'initial publisher join and publication';
  const initial = await join(publisher, publisherToken, true);
  phase = 'initial SDK media';
  const samples = await within(phase, audioSample);
  assert.equal(publisherSockets[0].route, expectedPath);
  assert.ok(publisherSockets[0].incoming[0]?.includes(1), 'first binary response contains Join');
  assert.ok(publisherSockets[0].outgoing.some(tags => tags.includes(4) || tags.includes(1)), 'SDK sent actual publication or negotiation traffic');

  phase = 'signal-only resume';
  await publisherSockets[0].client.close({ code: 1012, reason: 'fixture signal outage' });
  const resumed = await within(phase, async () => {
    const state = await connectionState(publisher);
    const resumeSocket = publisherSockets[1];
    if (state.state !== 'connected' || !state.events.includes('reconnected') ||
        !resumeSocket?.incoming.some(tags => tags.includes(19)) ||
        !resumeSocket.outgoing.some(tags => tags.includes(12))) return null;
    const current = await audioSample();
    return current?.id === samples.id && current.samples > samples.samples ? { state, samples: current } : null;
  });
  assert.equal(resumed.state.sid, initial.sid);
  assert.equal(publisherSockets[1].route, expectedPath);
  const order = publisherSockets[1].order;
  const resumeIndex = order.findIndex(message => message.side === 'server' && message.tags.includes(19));
  const syncIndex = order.findIndex(message => message.side === 'client' && message.tags.includes(12));
  assert.ok(resumeIndex >= 0 && syncIndex > resumeIndex);
  console.log(`R0_SIGNAL_SDK_RESUME path=${publisherSockets[1].route} sid_preserved=true reconnect_response_before_sync_state=true audio_stats_id_preserved=true`);

  phase = restartNode ? 'full SDK reconnect after node restart' : 'full SDK reconnect after participant removal';
  let releaseDial;
  holdDial = new Promise(resolve => { releaseDial = resolve; });
  try {
    const current = publisherSockets.at(-1);
    await current.client.close({ code: 1012, reason: 'fixture full reconnect trigger' });
    if (restartNode) {
      await restartFixtureNode();
    } else {
      const response = await fetch(endpoint.replace('ws:', 'http:') + '/twirp/livekit.RoomService/RemoveParticipant', {
        method: 'POST',
        headers: { Authorization: `Bearer ${adminToken}`, 'Content-Type': 'application/json' },
        body: JSON.stringify({ room: roomName, identity: 'signal-browser-publisher' }),
        signal: AbortSignal.timeout(4000),
      });
      assert.equal(response.status, 200);
      await response.text();
    }
  } finally {
    holdDial = undefined;
    releaseDial();
  }
  const rejoined = await within(phase, async () => {
    const state = await connectionState(publisher);
    if (state.state !== 'connected' || state.sid === initial.sid || !state.events.includes('reconnecting')) return null;
    if (restartNode) {
      const receiver = await connectionState(subscriber);
      if (receiver.state !== 'connected' || receiver.sid === initialSubscriber.sid) return null;
    }
    const current = await audioSample();
    return current && current.id !== samples.id ? { state, samples: current } : null;
  }, 12000);
  const newSockets = publisherSockets.slice(2);
  const leaveIndex = newSockets.findIndex(socket => socket.incoming.some(tags => tags.includes(8)));
  const joinIndex = newSockets.findIndex(socket => socket.incoming[0]?.includes(1));
  assert.ok(leaveIndex >= 0 && joinIndex > leaveIndex, 'stale resume receives Leave before the subsequent fresh Join');
  const staleResume = newSockets[leaveIndex];
  assert.equal(staleResume.leave?.reason, DisconnectReason.STATE_MISMATCH);
  assert.equal(staleResume.leave?.action, LeaveRequest_Action.RECONNECT);
  assert.equal(staleResume.route, expectedPath);
  assert.equal(newSockets[joinIndex].route, expectedPath);
  assert.notEqual(rejoined.state.sid, initial.sid);
  console.log(`R0_SIGNAL_SDK_FULL_RECONNECT stale_resume_leave=8 fresh_join=1 sid_replaced=true audio_replaced=true reason=STATE_MISMATCH action=RECONNECT path=${expectedPath} chromium=${browser.version()} sdk=${initial.version}`);
  if (restartNode) console.log('R0_SIGNAL_SDK_BOTH_SEATS_REJOINED');
  await Promise.all([publisher, subscriber].map(page => page.evaluate(async () => {
    await window.signalProof.room.disconnect();
    await window.signalProof.context.close();
  })));
} catch (error) {
  const sdkError = error.message?.match(/SDK_(?:CONNECT|PUBLISH) name=\w+ code=\w+(?: reason=\w+ status=\w+)?/)?.[0];
  const safeMessage = error.message?.startsWith('timed out during ') ? error.message : sdkError ?? error.name;
  console.error(`R0 signal probe failed during ${phase} (${safeMessage})`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  await new Promise(resolve => fixture.close(resolve));
}
