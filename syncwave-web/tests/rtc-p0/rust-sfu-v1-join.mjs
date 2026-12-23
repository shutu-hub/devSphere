import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { createServer as createHttpServer, request } from 'node:http';
import { createServer as createTlsServer, request as tlsRequest } from 'node:https';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';
import { chromium } from 'playwright';
import { launchWithTurnFixtureTrust } from './chromium-fixture-trust.mjs';
import { directRtxProxy } from './direct-rtx-proxy.mjs';
import { startWeakTurnLink, weakTurnProfile } from './weak-turn-link.mjs';
import { turnFeedbackObserver } from './turn-feedback-observer.mjs';

const require = createRequire(import.meta.url);
const sdkRequire = createRequire(require.resolve('livekit-client'));
const { AddTrackRequest, ClientInfo, DisconnectReason, JoinRequest, LeaveRequest_Action, ParticipantInfo_State,
  RequestResponse_Reason, SignalRequest, SignalResponse, TrackSource, TrackType, WrappedJoinRequest } = sdkRequire('@livekit/protocol');
const endpoints = JSON.parse(process.env.SYNCWAVE_RTC_PREFLIGHT_ENDPOINTS);
const tokens = [process.env.SYNCWAVE_RTC_PREFLIGHT_FIRST, process.env.SYNCWAVE_RTC_PREFLIGHT_SECOND];
const claims = tokens.map(token => JSON.parse(Buffer.from(token.split('.')[1], 'base64url')));
const certificate = process.env.SYNCWAVE_RTC_R1_WSS_CERT_DIR;
const withOpus = process.env.SYNCWAVE_RTC_R1_WSS_OPUS === 'true';
const withVp8 = process.env.SYNCWAVE_RTC_R1_WSS_VP8 === 'true';
const withSimulcast = process.env.SYNCWAVE_RTC_R1_WSS_SIMULCAST === 'true';
const observerToken = process.env.SYNCWAVE_RTC_PREFLIGHT_OBSERVER;
const observerClaims = observerToken && JSON.parse(Buffer.from(observerToken.split('.')[1], 'base64url'));
const goAdaptiveReference = process.env.SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE === 'true';
const goSendSideBwe = process.env.SYNCWAVE_RTC_R1_GO_SEND_SIDE_BWE === 'true';
const withShare = process.env.SYNCWAVE_RTC_R1_WSS_SHARE === 'true';
const withShareCoexist = process.env.SYNCWAVE_RTC_R1_WSS_SHARE_COEXIST === 'true';
const withSharePriority = process.env.SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY === 'true';
const withH264 = process.env.SYNCWAVE_RTC_R1_WSS_H264 === 'true';
const withRtx = process.env.SYNCWAVE_RTC_R1_RTX === 'true';
const turnTransport = process.env.SYNCWAVE_R0_TURN_TRANSPORT;
const weakTurnSeed = Number(process.env.SYNCWAVE_RTC_R1_WEAK_TURN_SEED ?? 0);
const withTwcc = process.env.SYNCWAVE_RTC_R1_TWCC === 'true';
const withRtcpReports = process.env.SYNCWAVE_RTC_R1_RTCP_REPORTS === 'true';
const relayOnly = turnTransport ? {
  iceTransportPolicy: 'relay',
  iceServers: [{ urls: process.env.SYNCWAVE_R0_TURN_URL,
    username: process.env.SYNCWAVE_R0_TURN_USERNAME, credential: process.env.SYNCWAVE_R0_TURN_PASSWORD }],
} : undefined;
const h264Format = withH264 ? (process.env.SYNCWAVE_RTC_R1_H264_FORMAT ?? '42e01f/1').split('/') : null;
const withResume = process.env.SYNCWAVE_RTC_R1_WSS_RESUME === 'true';
const withRefresh = process.env.SYNCWAVE_RTC_R1_WSS_REFRESH === 'true';
const tlsMaterial = { cert: await readFile(join(certificate, 'turn.pem')), key: await readFile(join(certificate, 'turn-key.pem')) };
const wireProbes = [];
const weakTurnCleanup = [];

const web = createHttpServer((_request, response) => {
  response.setHeader('Content-Type', 'text/html; charset=utf-8');
  response.end('<!doctype html><title>SDK media admission</title>');
});
await new Promise((resolve, reject) => { web.once('error', reject); web.listen(0, '127.0.0.1', resolve); });

async function relay(target) {
  assert.match(target, /^http:\/\/127\.0\.0\.1:\d+$/);
  const allowed = new Set(['/rtc/v1', '/rtc/v1/validate']);
  const sockets = new Set();
  const forward = incoming => request(new URL(incoming.url, target), {
    method: incoming.method, headers: incoming.headers,
  });
  const server = createTlsServer(tlsMaterial, (incoming, response) => {
    if (!allowed.has(new URL(incoming.url, target).pathname)) {
      response.end();
      return;
    }
    const upstream = forward(incoming);
    upstream.on('response', received => {
      response.writeHead(received.statusCode, received.headers);
      received.pipe(response);
    });
    upstream.on('error', () => response.destroy());
    incoming.pipe(upstream);
  });
  const track = socket => {
    sockets.add(socket);
    socket.once('close', () => sockets.delete(socket));
  };
  server.on('connection', track);
  server.on('upgrade', (incoming, socket, head) => {
    if (!allowed.has(new URL(incoming.url, target).pathname)) {
      socket.end('HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n');
      return;
    }
    const upgrade = forward(incoming);
    upgrade.once('error', () => socket.destroy());
    upgrade.once('response', received => {
      socket.end(`HTTP/1.1 ${received.statusCode} ${received.statusMessage}\r\nConnection: close\r\n\r\n`);
      received.resume();
    });
    upgrade.once('upgrade', (received, upstream, data) => {
      track(upstream);
      const headers = [];
      for (let index = 0; index < received.rawHeaders.length; index += 2) {
        headers.push(`${received.rawHeaders[index]}: ${received.rawHeaders[index + 1]}`);
      }
      socket.write(`HTTP/1.1 101 Switching Protocols\r\n${headers.join('\r\n')}\r\n\r\n`);
      if (head.length) upstream.write(head);
      if (data.length) socket.write(data);
      socket.pipe(upstream).pipe(socket);
      socket.once('error', () => upstream.destroy());
      upstream.once('error', () => socket.destroy());
      socket.once('close', () => upstream.destroy());
      upstream.once('close', () => socket.destroy());
    });
    upgrade.end();
  });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', resolve); });
  const endpoint = new URL(`https://turn.syncwave.test:${server.address().port}/`);
  return { endpoint, close: async () => {
    for (const socket of sockets) socket.destroy();
    await new Promise(resolve => server.close(resolve));
  } };
}

function observeResponse(capture, payload) {
  const response = SignalResponse.fromBinary(payload).message;
  capture.frames.push(response.case);
  if (withShare && response.case === 'requestResponse' && response.value.request.case === 'addTrack') {
    capture.trackResponses.set(response.value.request.value.cid, response.value.reason);
  }
  if (withRefresh && response.case === 'refreshToken') {
    const { exp, nbf, sub, video } = JSON.parse(Buffer.from(response.value.split('.')[1], 'base64url'));
    capture.refreshes.push({ exp, nbf, sub, video, token: response.value });
  }
  const participants = response.case === 'update' ? response.value.participants
    : response.case === 'join' ? [response.value.participant, ...response.value.otherParticipants] : [];
  for (const member of participants) {
    if (member) capture.participantStates.set(member.sid, member.state);
    if (member && capture.participantTracks) {
      capture.participantTracks.set(member.sid, { version: member.version, tracks: member.tracks.map(track => ({ sid: track.sid, type: track.type })) });
    }
    if (member?.state === ParticipantInfo_State.ACTIVE) capture.activeParticipants.add(member.sid);
  }
  return response.case;
}

async function browserJoin(browser, endpoint, token, claim, role, observeRtx = false) {
  const page = await browser.newPage();
  const wire = observeRtx ? await directRtxProxy() : null;
  if (wire) wireProbes.push(wire);
  let rtcConfig = relayOnly;
  let weakLink = null;
  const shaped = weakTurnSeed && (!observerToken || role === 'adaptive-subscriber');
  const feedback = shaped && (withTwcc || withRtcpReports) ? turnFeedbackObserver() : null;
  if (shaped) {
    const relay = /^turn:127\.0\.0\.1:(\d+)\?transport=udp$/.exec(relayOnly.iceServers[0].urls);
    assert.ok(relay, 'the shaped link requires the isolated Pion TURN/UDP endpoint');
    const seed = role === 'publisher' ? weakTurnSeed : weakTurnSeed ^ 0x26eb018a;
    weakLink = await startWeakTurnLink({ after: callback => weakTurnCleanup.push(callback) },
      Number(relay[1]), seed, role, undefined, feedback?.observe, observerToken || withSharePriority ? 0 : undefined);
    rtcConfig = { ...relayOnly, iceServers: [{ ...relayOnly.iceServers[0], urls: `turn:127.0.0.1:${weakLink.port}?transport=udp` }] };
  }
  const capture = { frames: [], closedAt: 0, origin: null, activeParticipants: new Set(), participantStates: new Map(),
    refreshes: [], trackResponses: new Map() };
  if (observerToken) capture.participantTracks = new Map();
  const resumeSockets = [];
  if (withResume || wire) await page.routeWebSocket(url => new URL(url).pathname === '/rtc/v1', client => {
    const server = client.connectToServer();
    const route = { client, frames: [], closedAt: 0 };
    resumeSockets.push(route);
    capture.closedAt = 0;
    capture.origin = new URL(client.url()).origin;
    server.onMessage(message => {
      if (Buffer.isBuffer(message)) {
        route.frames.push(`server:${observeResponse(capture, message)}`);
        if (wire) {
          const signal = SignalResponse.fromBinary(message);
          const reply = signal.message;
          if (reply.case === 'answer' || reply.case === 'offer') {
            reply.value.sdp = wire.rewriteSdp(reply.value.sdp);
            message = Buffer.from(signal.toBinary());
          } else if (reply.case === 'trickle' && reply.value.candidateInit) {
            const candidate = JSON.parse(reply.value.candidateInit);
            if (candidate.candidate) candidate.candidate = wire.rewriteCandidate(candidate.candidate);
            reply.value.candidateInit = JSON.stringify(candidate);
            message = Buffer.from(signal.toBinary());
          }
        }
      }
      client.send(message);
    });
    client.onMessage(message => {
      if (Buffer.isBuffer(message)) route.frames.push(`client:${SignalRequest.fromBinary(message).message.case}`);
      server.send(message);
    });
    server.onClose((code, reason) => {
      route.closedAt ||= Date.now();
      if (resumeSockets.at(-1) === route) capture.closedAt = route.closedAt;
      void client.close({ code, reason });
    });
  });
  else page.on('websocket', socket => {
    const url = new URL(socket.url());
    if (url.protocol !== 'wss:' || url.pathname !== '/rtc/v1' || capture.origin) return;
    capture.origin = url.origin;
    socket.on('framereceived', ({ payload }) => {
      if (Buffer.isBuffer(payload)) {
        // Retain frame types only. SDP, credentials and ICE addresses stay off the trace.
        observeResponse(capture, payload);
      }
    });
    socket.on('close', () => { capture.closedAt = Date.now(); });
  });
  await page.addInitScript(({ h264Format, withRtx }) => {
    const NativePeer = window.RTCPeerConnection;
    window.fixturePeers = [];
    window.fixtureSdp = [];
    window.RTCPeerConnection = class extends NativePeer {
      constructor(config) {
        super(config);
        window.fixturePeers.push(this);
      }

      addTransceiver(track, options) {
        const transceiver = super.addTransceiver(track, options);
        if (h264Format && (track === 'video' || track?.kind === 'video')) {
          const [profile, mode] = h264Format;
          const available = RTCRtpReceiver.getCapabilities('video').codecs;
          const selected = available.find(codec =>
            codec.mimeType.toLowerCase() === 'video/h264' &&
            codec.sdpFmtpLine?.includes(`profile-level-id=${profile}`) && codec.sdpFmtpLine.includes(`packetization-mode=${mode}`));
          if (!selected) throw new Error(`fixed Chromium has no ${profile}/${mode} H.264 codec`);
          const repair = available.find(codec => codec.mimeType.toLowerCase() === 'video/rtx');
          if (withRtx && !repair) throw new Error('fixed Chromium has no RTX codec');
          const preferences = withRtx ? [selected, repair] : [selected];
          const set = transceiver.setCodecPreferences.bind(transceiver);
          set(preferences);
          transceiver.setCodecPreferences = () => set(preferences);
        }
        return transceiver;
      }

      async setRemoteDescription(description) {
        try {
          await super.setRemoteDescription(description);
        } catch (error) {
          // Keep the browser's SDP rejection and media sections, with no transport lines.
          const rejected = description.sdp?.split(/\r?\n/).filter(line =>
            /^(m=|a=(?:mid|rtpmap|fmtp):|a=(?:recvonly|sendonly|inactive|sendrecv)$)/.test(line));
          window.fixtureSdp.push({ name: error.name, reason: error.errorDetail ?? error.message,
            line: error.sdpLineNumber, rejected });
          throw error;
        }
      }
    };
  }, { h264Format, withRtx });
  await page.goto(`http://127.0.0.1:${web.address().port}/`);
  await page.addScriptTag({ path: require.resolve('livekit-client') });
  const url = endpoint.href.replace('https:', 'wss:');
  const joined = await page.evaluate(async ({ url, token, rtcConfig }) => {
    const room = new window.LivekitClient.Room({ singlePeerConnection: true });
    try {
      await room.connect(url, token, { autoSubscribe: false, websocketTimeout: 4000, rtcConfig });
    } catch (error) {
      return { rejected: true, name: error.name, reason: Number(error.reason), status: Number(error.status) };
    }
    window.fixtureRoom = room;
    let transport;
    let candidatePair;
    for (const deadline = performance.now() + 2500; performance.now() < deadline;) {
      const reports = [...(await window.fixturePeers[0].getStats()).values()];
      transport = reports.find(entry => entry.type === 'transport' && entry.selectedCandidatePairId);
      candidatePair = reports.find(entry => entry.id === transport?.selectedCandidatePairId);
      if (transport?.dtlsState === 'connected' && candidatePair?.state === 'succeeded') break;
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    return { room: room.name, identity: room.localParticipant.identity, sid: room.localParticipant.sid,
      state: room.state, peers: window.fixturePeers.length, dtls: transport?.dtlsState,
      srtp: transport?.srtpCipher, pair: candidatePair?.state };
  }, { url, token, rtcConfig });
  assert.ok(!joined.rejected, `SDK join rejected: ${JSON.stringify(joined)}, frames=${capture.frames.join(',')}`);
  assert.equal(joined.room, claim.video.room);
  assert.equal(joined.identity, claim.sub);
  assert.equal(joined.state, 'connected');
  assert.equal(joined.peers, 1);
  assert.equal(joined.dtls, 'connected');
  assert.ok(joined.srtp);
  assert.equal(joined.pair, 'succeeded');
  assert.equal(capture.origin, new URL(url).origin);
  assert.equal(capture.frames[0], 'join');
  assert.ok(capture.frames.indexOf('answer') > 0);
  if (relayOnly) await assertTurnPath(page, rtcConfig.iceServers[0].urls);
  return { page, capture, sid: joined.sid, resumeSockets, wire, weakLink, feedback, turnUrl: rtcConfig?.iceServers[0].urls };
}

async function assertTurnPath(page, expectedUrl) {
  let observed;
  for (const deadline = performance.now() + (weakTurnSeed ? 4000 : 2500);
    performance.now() < deadline; await sleep(60)) {
    observed = await page.evaluate(async () => {
      const reports = await window.fixturePeers[0].getStats();
      const transport = [...reports.values()].find(entry => entry.type === 'transport' && entry.selectedCandidatePairId);
      const pair = reports.get(transport?.selectedCandidatePairId);
      const candidate = reports.get(pair?.localCandidateId);
      return { type: candidate?.candidateType, relayProtocol: candidate?.relayProtocol, state: pair?.state,
        received: pair?.bytesReceived, sent: pair?.bytesSent, rttMs: pair?.currentRoundTripTime * 1000,
        url: candidate?.url };
    });
    if (observed.type) assert.equal(observed.type, 'relay');
    if (observed.relayProtocol) assert.equal(observed.relayProtocol, turnTransport);
    if (observed.state === 'succeeded' && observed.type === 'relay' && observed.relayProtocol === turnTransport &&
        observed.received > 0 && observed.sent > 0) {
      if (weakTurnSeed) assert.equal(observed.url, expectedUrl, 'the browser must select the shaped TURN endpoint');
      return observed;
    }
  }
  assert.fail(`expected a succeeded ${turnTransport} relay with actual traffic: ${JSON.stringify(observed)}`);
}

async function logTurnMedia(engine, peers) {
  if (!relayOnly) return;
  const paths = await Promise.all(peers.map(peer => assertTurnPath(peer.page, peer.turnUrl)));
  console.log(`R1_V1_TURN engine=${engine} paths=${JSON.stringify(paths)}`);
}

async function joinBoth(browser, endpoint, engine) {
  const adaptive = observerToken && engine === (goAdaptiveReference ? 'go' : 'rust');
  const one = await browserJoin(browser, endpoint, tokens[0], claims[0], 'publisher', withRtx);
  const two = await browserJoin(browser, endpoint, tokens[1], claims[1], adaptive ? 'adaptive-subscriber' : 'subscriber', withRtx);
  const peers = [one, two];
  if (adaptive) peers.push(await browserJoin(browser, endpoint, observerToken, observerClaims, 'observer'));
  assert.equal(new Set(peers.map(peer => peer.sid)).size, peers.length);
  for (const { page } of peers) {
    await page.waitForFunction(count => window.fixtureRoom.remoteParticipants.size === count, peers.length - 1, { timeout: 3000 });
  }
  const observedActive = () => peers.every(peer => peers.every(other => peer === other || peer.capture.activeParticipants.has(other.sid)));
  const rosterStart = performance.now();
  for (const deadline = rosterStart + (weakTurnSeed ? 8000 : 2500); performance.now() < deadline;) {
    if (observedActive()) break;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  if (weakTurnSeed) {
    const sides = [[one, two], [two, one]].map(([peer, remote]) => ({
      local: peer.capture.participantStates.get(peer.sid), remote: peer.capture.participantStates.get(remote.sid),
      observedRemoteActive: peer.capture.activeParticipants.has(remote.sid), frames: peer.capture.frames,
    }));
    console.log(`R1_V1_WEAK_ROSTER engine=${engine} elapsedMs=${Math.ceil(performance.now() - rosterStart)} ${JSON.stringify(sides)}`);
  }
  assert.ok(observedActive(), 'all SDKs must observe their remote participants as ACTIVE after the real DTLS handshake');
  return peers;
}

function makeResumeUrl(endpoint, participantSid, token) {
  const joinRequest = new JoinRequest({ clientInfo: new ClientInfo({ protocol: 20 }), reconnect: true, participantSid }).toBinary();
  const encoded = Buffer.from(new WrappedJoinRequest({ joinRequest }).toBinary()).toString('base64')
    .replaceAll('+', '-').replaceAll('/', '_');
  const url = new URL('/rtc/v1', endpoint.href);
  url.search = new URLSearchParams({ access_token: token, join_request: encoded }).toString();
  return url;
}

async function verifyRevokedResume(endpoint, sid, token) {
  const url = makeResumeUrl(endpoint, sid, token);
  const ca = await readFile(join(certificate, 'root.pem'));
  const status = await new Promise((resolve, reject) => {
    const probe = tlsRequest({
      host: '127.0.0.1', port: url.port, path: url.pathname + url.search, servername: url.hostname, ca,
      headers: {
        Connection: 'Upgrade', Upgrade: 'websocket', 'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': randomBytes(16).toString('base64'),
      },
    }, response => {
      resolve(response.statusCode);
      response.resume();
    });
    probe.once('upgrade', (_response, socket) => { socket.destroy(); resolve(101); });
    probe.once('error', reject);
    probe.setTimeout(4000, () => probe.destroy(new Error('revoked resume handshake timed out')));
    probe.end();
  });
  assert.equal(status, 403, 'real WSS resume with an otherwise-valid grant must be denied after revocation');
  console.log('R1_V1_RESUME_REVOKED successfulUpgrade=false status=403');
}

async function verifyMissingResume(browser, endpoint) {
  const page = await browser.newPage();
  try {
    await page.goto(`http://127.0.0.1:${web.address().port}/`);
    const url = makeResumeUrl(endpoint, 'PA_missing', tokens[0]);
    url.protocol = 'wss:';
    const response = await page.evaluate(url => new Promise((resolve, reject) => {
      const socket = new WebSocket(url);
      socket.binaryType = 'arraybuffer';
      const timer = setTimeout(() => {
        socket.close();
        reject(new Error('missing resume response'));
      }, 4000);
      socket.onmessage = event => {
        clearTimeout(timer);
        resolve([...new Uint8Array(event.data)]);
        socket.close();
      };
      socket.onerror = () => {
        clearTimeout(timer);
        reject(new Error('resume websocket failed'));
      };
    }), url.href);
    const message = SignalResponse.fromBinary(Uint8Array.from(response)).message;
    assert.equal(message.case, 'leave');
    assert.equal(message.value.reason, DisconnectReason.STATE_MISMATCH);
    assert.equal(message.value.action, LeaveRequest_Action.RECONNECT);
  } finally {
    await page.close();
  }
}

async function observedClose(capture, startedAt, label) {
  assert.ok(Number.isSafeInteger(startedAt));
  const deadline = performance.now() + 3000;
  while (!capture.closedAt && performance.now() < deadline) {
    await new Promise(resolve => setTimeout(resolve, 30));
  }
  const elapsed = capture.closedAt - startedAt;
  assert.ok(elapsed >= 0 && elapsed <= 3000,
    `${label} WSS close exceeded budget: started=${startedAt}, closed=${capture.closedAt}, elapsed=${elapsed}`);
  return elapsed;
}

async function audioStats(page) {
  return page.evaluate(async () => {
    const reports = await window.fixturePeers[0].getStats();
    const entries = [...reports.values()];
    const inbound = entries.filter(row => row.type === 'inbound-rtp' && row.kind === 'audio');
    const outbound = entries.filter(row => row.type === 'outbound-rtp' && row.kind === 'audio');
    const listen = window.fixtureOpus;
    let toneDb = null;
    if (listen?.analyser) {
      const bins = new Float32Array(listen.analyser.frequencyBinCount);
      listen.analyser.getFloatFrequencyData(bins);
      const value = bins[Math.round(440 * listen.analyser.fftSize / listen.audio.sampleRate)];
      if (Number.isFinite(value)) toneDb = value;
    }
    return {
      inboundIds: inbound.map(row => row.id).sort(),
      received: inbound.reduce((sum, row) => sum + row.packetsReceived, 0),
      sent: outbound.reduce((sum, row) => sum + row.packetsSent, 0),
      samples: inbound.reduce((sum, row) => sum + row.totalSamplesReceived - (row.concealedSamples ?? 0), 0),
      concealed: inbound.reduce((sum, row) => sum + (row.concealedSamples ?? 0), 0),
      opus: inbound.some(row => reports.get(row.codecId)?.mimeType.toLowerCase() === 'audio/opus'),
      playing: Boolean(listen?.element && !listen.element.paused && listen.element.currentTime > 0),
      toneDb,
    };
  });
}

async function observeOpus(subscriber) {
  await subscriber.page.evaluate(async () => {
    const { RoomEvent, Track } = window.LivekitClient;
    const audio = new AudioContext({ sampleRate: 48000 });
    const analyser = audio.createAnalyser();
    analyser.fftSize = 4096;
    const silence = audio.createGain();
    silence.gain.value = 0;
    analyser.connect(silence).connect(audio.destination);
    await audio.resume();
    const fixture = { audio, analyser, element: null, attached: 0 };
    window.fixtureOpus = fixture;
    window.fixtureRoom.on(RoomEvent.TrackSubscribed, track => {
      if (track.kind !== Track.Kind.Audio) return;
      fixture.source?.disconnect();
      fixture.source = audio.createMediaStreamSource(new MediaStream([track.mediaStreamTrack]));
      fixture.source.connect(analyser);
      const element = track.attach();
      element.volume = 0;
      element.autoplay = true;
      document.body.append(element);
      fixture.element = element;
      fixture.attached++;
    });
  });
}

async function verifyOpus([publisher, subscriber], engine, direction) {
  await observeOpus(subscriber);
  const published = await publisher.page.evaluate(async () => {
    const { Track } = window.LivekitClient;
    const audio = new AudioContext({ sampleRate: 48000 });
    const oscillator = audio.createOscillator();
    oscillator.frequency.value = 440;
    const gain = audio.createGain();
    gain.gain.value = 0.2;
    const output = audio.createMediaStreamDestination();
    oscillator.connect(gain).connect(output);
    oscillator.start();
    await audio.resume();
    window.fixturePublicationAudio = audio;
    try {
      const publication = await window.fixtureRoom.localParticipant.publishTrack(output.stream.getAudioTracks()[0], {
        source: Track.Source.Microphone, red: false,
      });
      return { sid: publication.trackSid };
    } catch (error) {
      return { failed: true, name: error.name, reason: Number(error.reason) };
    }
  });
  assert.match(published.sid ?? '', /^TR_/, `${engine} did not publish: ${JSON.stringify(published)}`);
  await subscriber.page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
    .some(participant => participant.trackPublications.has(sid)), published.sid, { timeout: 3500 });
  assert.equal((await audioStats(subscriber.page)).received, 0, `${engine} must honor autoSubscribe=false`);

  const subscribe = value => subscriber.page.evaluate(({ sid, value }) => {
    const publication = [...window.fixtureRoom.remoteParticipants.values()]
      .find(participant => participant.trackPublications.has(sid)).trackPublications.get(sid);
    publication.setSubscribed(value);
  }, { sid: published.sid, value });
  const waitForAudio = async attachment => {
    await subscriber.page.waitForFunction(n => window.fixtureOpus.attached >= n, attachment, { timeout: 5000 });
    const base = await audioStats(subscriber.page);
    let last;
    for (const deadline = performance.now() + 4500; performance.now() < deadline;) {
      last = await audioStats(subscriber.page);
      const decoded = last.samples - base.samples;
      if (last.received > base.received && decoded >= 24_000 && last.opus && last.playing &&
        Number.isFinite(last.toneDb) && last.toneDb > -65) return decoded;
      await new Promise(resolve => setTimeout(resolve, 75));
    }
    throw Error(`${engine} missing decoded 440 Hz audio: ${JSON.stringify(last)}`);
  };
  await subscribe(true);
  const first = await waitForAudio(1);
  await subscribe(false);
  const senderBefore = (await audioStats(publisher.page)).sent;
  let stable;
  for (const deadline = performance.now() + 4500; performance.now() < deadline;) {
    const before = await audioStats(subscriber.page);
    await new Promise(resolve => setTimeout(resolve, 850));
    const after = await audioStats(subscriber.page);
    if (after.received === before.received) { stable = after; break; }
  }
  assert.ok(stable, `${engine} received RTP after unsubscribe`);
  assert.ok((await audioStats(publisher.page)).sent > senderBefore, `${engine} publisher must keep sending`);
  await subscribe(true);
  const replay = await waitForAudio(2);
  console.log(`R1_V1_OPUS engine=${engine} direction=${direction} firstSamples=${first} resubscribeSamples=${replay} unsubscribeRtpStopped=true audioTone=true`);
}

async function verifyBidirectionalOpus([one, two], engine) {
  await Promise.all([verifyOpus([one, two], engine, 'a-to-b'), verifyOpus([two, one], engine, 'b-to-a')]);
}

async function verifySoftResume([publisher, subscriber], engine) {
  const before = await audioStats(subscriber.page);
  assert.ok(before.inboundIds.length && before.playing);
  assert.equal(publisher.resumeSockets.length, 1);
  await publisher.resumeSockets[0].client.close({ code: 1012, reason: 'isolated signal outage' });
  let final;
  for (const deadline = performance.now() + 6500; performance.now() < deadline;) {
    const session = await publisher.page.evaluate(() => ({
      state: window.fixtureRoom.state,
      sid: window.fixtureRoom.localParticipant.sid,
      peers: window.fixturePeers.length,
    }));
    const audio = await audioStats(subscriber.page);
    const messages = publisher.resumeSockets[1]?.frames ?? [];
    final = { session, messages, audio };
    const resume = messages.indexOf('server:reconnect');
    const sync = messages.indexOf('client:syncState');
    if (session.state === 'connected' && session.sid === publisher.sid && session.peers === 1 && resume >= 0 && sync > resume &&
        audio.inboundIds.join(',') === before.inboundIds.join(',') && audio.samples > before.samples && audio.playing && audio.toneDb > -65) {
      console.log(`R1_V1_RESUME engine=${engine} sameSid=true sameAudioStats=true decodedSamples=${audio.samples - before.samples} reconnectBeforeSync=true`);
      return;
    }
    if (messages.includes('server:leave')) break;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  assert.fail(`${engine} failed same-SID soft resume: ${JSON.stringify({
    messages: final?.messages, state: final?.session.state,
    sameSid: final?.session.sid === publisher.sid, peers: final?.session.peers,
    audioContinued: (final?.audio.samples ?? 0) > before.samples,
  })}`);
}

async function waitForInitialExpiry({ capture }, original) {
  const initialExpiry = original.exp * 1000;
  assert.ok(initialExpiry > Date.now(), 'initial ticket must still be valid when the lifetime check begins');
  await new Promise(resolve => setTimeout(resolve, initialExpiry - Date.now() + 150));
  const fresh = capture.refreshes.findLast(candidate => candidate.exp * 1000 > Date.now());
  assert.ok(fresh, 'the SDK did not receive a refresh grant which outlives the original ticket');
  assert.ok(fresh.exp > fresh.nbf && fresh.exp - fresh.nbf <= 30, 'refresh grants must remain short-lived');
  assert.equal(fresh.sub, original.sub);
  assert.deepEqual(fresh.video, original.video, 'a signal refresh must preserve the exact media grant');
  console.log('R1_V1_REFRESH initialGrantExpired=true sameRoomSeatAndGrant=true freshGrantAvailable=true');
}

async function videoStats(page, source) {
  return page.evaluate(async source => {
    const reports = await window.fixturePeers[0].getStats();
    const entries = [...reports.values()];
    const inbound = entries.filter(row => row.type === 'inbound-rtp' && row.kind === 'video');
    const outbound = entries.filter(row => row.type === 'outbound-rtp' && row.kind === 'video');
    const display = source ? window.fixtureVideos?.[source] : window.fixtureVideo;
    const presentedTrack = display?.element?.srcObject?.getVideoTracks()[0]?.id;
    const decoded = inbound.filter(row => row.trackIdentifier === presentedTrack);
    const format = decoded.map(row => reports.get(row.codecId)).find(Boolean);
    const encoded = outbound.find(row => row.framesEncoded > 0);
    const encoderFormat = encoded && reports.get(encoded.codecId);
    return {
      received: inbound.reduce((sum, row) => sum + row.packetsReceived, 0),
      sent: outbound.reduce((sum, row) => sum + row.packetsSent, 0),
      frames: decoded.reduce((sum, row) => sum + row.framesDecoded, 0),
      freezesMs: decoded.reduce((sum, row) => sum + (row.totalFreezesDuration ?? 0) * 1000, 0),
      droppedFrames: decoded.reduce((sum, row) => sum + (row.framesDropped ?? 0), 0),
      jitterBufferMs: decoded.reduce((sum, row) => sum + (row.jitterBufferDelay ?? 0) * 1000, 0),
      jitterTargetMs: decoded.reduce((sum, row) => sum + (row.jitterBufferTargetDelay ?? 0) * 1000, 0),
      jitterEmitted: decoded.reduce((sum, row) => sum + (row.jitterBufferEmittedCount ?? 0), 0),
      keyframes: decoded.reduce((sum, row) => sum + row.keyFramesDecoded, 0),
      pli: outbound.reduce((sum, row) => sum + (row.pliCount ?? 0), 0),
      mime: format?.mimeType.toLowerCase(),
      fmtp: format?.sdpFmtpLine,
      primary: decoded[0]?.ssrc,
      primaryPt: format?.payloadType,
      nacks: decoded.reduce((sum, row) => sum + (row.nackCount ?? 0), 0),
      plisRequested: decoded.reduce((sum, row) => sum + (row.pliCount ?? 0), 0),
      uplink: { primary: encoded?.ssrc, primaryPt: encoderFormat?.payloadType, nacks: encoded?.nackCount ?? 0,
        framesEncoded: encoded?.framesEncoded, keyframesEncoded: encoded?.keyFramesEncoded, framesDrawn: window.fixtureVisual?.framesDrawn },
      presented: display?.presented ?? 0,
      changed: display?.colors.size ?? 0,
      width: display?.element?.videoWidth,
      height: display?.element?.videoHeight,
      lastFrame: display?.lastFrame,
      screenBandContrast: display?.screenBandContrast,
    };
  }, source);
}

async function publisherLayers(page) {
  return page.evaluate(async () => {
    const peer = window.fixturePeers[0];
    const stats = [...(await peer.getStats()).values()];
    const sender = peer.getSenders().find(sender => sender.track?.kind === 'video');
    return {
      encodings: sender?.getParameters().encodings?.map(({ rid, active, maxBitrate, scaleResolutionDownBy }) =>
        ({ rid, active, maxBitrate, scaleResolutionDownBy })),
      layers: stats.filter(row => row.type === 'outbound-rtp' && row.kind === 'video').map(row => ({
        ssrc: row.ssrc, rid: row.rid, width: row.frameWidth, height: row.frameHeight, frames: row.framesEncoded,
        packets: row.packetsSent, bytes: row.bytesSent, limit: row.qualityLimitationReason,
      })),
    };
  });
}

async function verifyLayerSettings(engine, sid, { page: publisher }, { page: subscriber }, initial) {
  for (const [quality, width, height] of [['LOW', 320, 180], ['HIGH', 640, 360]]) {
    const before = await videoStats(subscriber);
    const started = performance.now();
    await subscriber.evaluate(({ sid, quality }) => {
      const publication = [...window.fixtureRoom.remoteParticipants.values()]
        .map(participant => participant.trackPublications.get(sid)).find(Boolean);
      publication.setVideoQuality(window.LivekitClient.VideoQuality[quality]);
    }, { sid, quality });
    let after;
    for (const deadline = started + 6500; performance.now() < deadline; await sleep(75)) {
      after = await videoStats(subscriber);
      if (after.width === width && after.height === height && after.presented >= before.presented + 6) break;
    }
    const encodings = await publisher.evaluate(async () => [...(await window.fixturePeers[0].getStats()).values()]
      .filter(report => report.type === 'outbound-rtp' && report.kind === 'video' && report.framesEncoded)
      .map(({ rid, ssrc, frameWidth, frameHeight, framesEncoded }) => ({ rid, ssrc, frameWidth, frameHeight, framesEncoded })));
    console.log(`R1_V1_LAYER_SETTING engine=${engine} ${JSON.stringify({ quality, width, height,
      elapsedMs: Math.ceil(performance.now() - started), before, after, encodings })}`);
    assert.ok(encodings.some(encoding => encoding.rid === 'q') && encodings.some(encoding => encoding.rid === 'h'),
      `${engine} must send real VP8 frames on both negotiated RIDs`);
    assert.equal(after?.width, width, `${engine} must present the requested ${quality} video layer`);
    assert.equal(after?.height, height);
    assert.ok(after.presented >= before.presented + 6);
    assert.equal(after.primary, initial.primary, `${engine} must keep the subscription SSRC across layer switches`);
  }
}

async function verifyAdaptiveLayers(engine, videoSid, publisher, subscriber, observer) {
  await observeOpus(observer);
  try {
    await observer.page.waitForFunction(videoSid => [...window.fixtureRoom.remoteParticipants.values()]
      .some(peer => peer.trackPublications.has(videoSid) && peer.audioTrackPublications.size > 0), videoSid,
    { timeout: 5000, polling: 100 });
  } catch (error) {
    const known = await observer.page.evaluate(() => ({
      state: window.fixtureRoom.state,
      remotes: [...window.fixtureRoom.remoteParticipants.values()].map(peer => ({
        sid: peer.sid,
        tracks: [...peer.trackPublications.keys()],
        audio: [...peer.audioTrackPublications.keys()],
      })),
    }));
    console.log(`R1_V1_ADAPTIVE_ROSTER engine=${engine} ${JSON.stringify({ videoSid,
      publisherSid: publisher.sid, observerSid: observer.sid, known, observerFrames: observer.capture.frames,
      healthyUpdates: [...observer.capture.participantTracks], limitedUpdates: [...subscriber.capture.participantTracks] })}`);
    throw error;
  }
  await observer.page.evaluate(videoSid => {
    const peer = [...window.fixtureRoom.remoteParticipants.values()].find(peer => peer.trackPublications.has(videoSid));
    peer.trackPublications.get(videoSid).setSubscribed(true);
    for (const audio of peer.audioTrackPublications.values()) audio.setSubscribed(true);
  }, videoSid);
  const sample = async () => {
    const [limited, healthy, limitedAudio, healthyAudio] = await Promise.all([
      videoStats(subscriber.page), videoStats(observer.page), audioStats(subscriber.page), audioStats(observer.page),
    ]);
    return { limited, healthy, limitedAudio, healthyAudio };
  };
  const initialDeadline = performance.now() + 10000;
  let initial;
  let stableSince;
  const diagnostics = [];
  let nextDiagnosticAt = 0;
  while (performance.now() < initialDeadline) {
    initial = await sample();
    if (goAdaptiveReference && performance.now() >= nextDiagnosticAt) {
      nextDiagnosticAt = performance.now() + 500;
      const { limited, healthy } = initial;
      diagnostics.push({ at: Date.now(), upstream: await publisherLayers(publisher.page),
        limited: { width: limited.lastFrame?.width, decoded: limited.frames, received: limited.received },
        healthy: { width: healthy.lastFrame?.width, decoded: healthy.frames, received: healthy.received } });
    }
    if (initial.limited.width === 640 && initial.healthy.width === 640 && initial.healthy.presented >= 6 &&
      initial.limitedAudio.playing && initial.healthyAudio.playing && initial.healthyAudio.samples >= 24000) {
      stableSince ??= performance.now();
      if (performance.now() - stableSince >= 1500) break;
    } else {
      stableSince = undefined;
    }
    await sleep(75);
  }
  if (goAdaptiveReference) {
    console.log(`R1_V1_ADAPTIVE_WARMUP engine=${engine} ${JSON.stringify(diagnostics)}`);
  }
  assert.ok(initial?.limited.primary && initial?.healthy.primary && initial.healthyAudio.playing);
  assert.equal(initial.limited.width, 640);
  assert.equal(initial.healthy.width, 640);
  assert.ok(stableSince != null && performance.now() - stableSince >= 1500, 'both receivers must first sustain the high layer');
  console.log(`R1_V1_ADAPTIVE_CONNECTED engine=${engine} dualHigh=true`);

  const { weakLink, feedback } = subscriber;
  assert.ok(weakLink && feedback && !observer.weakLink && !publisher.weakLink);
  const relayPath = await subscriber.page.evaluate(async () => {
    const stats = await window.fixturePeers[0].getStats();
    const transport = [...stats.values()].find(report => report.type === 'transport' && report.selectedCandidatePairId);
    return stats.get(stats.get(transport.selectedCandidatePairId)?.remoteCandidateId)?.port;
  });
  feedback.watchFrames(initial.limited.primary);
  let previous = initial;
  const failedPhases = [];
  for (const { phase, rate, width } of [
    { phase: 'down', rate: 145_000, width: 320 },
    { phase: 'up', rate: weakTurnProfile.bitsPerSecond, width: 640 },
  ]) {
    const started = performance.now();
    const beforeLink = weakLink.snapshot();
    const changedAt = Date.now();
    weakLink.setDownloadRate(rate);
    let after;
    let firstTargetFrame;
    let firstHealthyDrop;
    let completed = false;
    while (performance.now() - started < 12000) {
      after = await sample();
      if (after.limited.lastFrame?.width === width && after.limited.lastFrame.at >= changedAt) {
        firstTargetFrame ??= after.limited.lastFrame;
      }
      if (after.healthy.lastFrame?.width !== 640) {
        firstHealthyDrop ??= { at: Date.now(), frame: after.healthy.lastFrame };
      }
      const audioContinued = ['limitedAudio', 'healthyAudio'].every(key => after[key].playing &&
        after[key].samples - previous[key].samples >= 24_000 && after[key].toneDb > -65 &&
        after[key].inboundIds.join(',') === initial[key].inboundIds.join(','));
      completed = Boolean(firstTargetFrame) && after.limited.lastFrame?.width === width && after.limited.lastFrame.streak >= 6 &&
        after.limited.primary === initial.limited.primary && after.healthy.primary === initial.healthy.primary &&
        after.healthy.presented >= previous.healthy.presented + 6 && audioContinued;
      if (completed) break;
      await sleep(75);
    }
    const afterLink = weakLink.snapshot();
    const reports = feedback.snapshot();
    const feedbackObserved = engine === 'rust' || goSendSideBwe
      ? reports.upload.twcc > 0 && reports.download.sequenceChanges > 10
      : reports.upload.receiverReports > 0 && reports.download.senderReports > 0;
    const passed = completed && !firstHealthyDrop && feedbackObserved;
    console.log(`R1_V1_ADAPTIVE engine=${engine} ${JSON.stringify({ phase, rate, width, completed: passed,
      limitedCompleted: completed, feedbackObserved,
      elapsedMs: Math.ceil(performance.now() - started), changedAt, relayPath, firstTargetFrame, firstHealthyDrop,
      previous, after, beforeLink, afterLink, reports,
      upstream: goAdaptiveReference ? await publisherLayers(publisher.page) : undefined })}`);
    console.log(`R1_V1_ADAPTIVE_WIRE engine=${engine} ${JSON.stringify({ phase, ssrc: initial.limited.primary,
      frames: feedback.frames().filter(frame => frame.offeredAt >= changedAt || frame.deliveredAt >= changedAt) })}`);
    if (!passed) failedPhases.push(phase);
    assert.equal(afterLink.download.bitsPerSecond, rate);
    previous = after;
  }
  assert.deepEqual(failedPhases, [], 'actual media must finish both switches with the healthy subscriber unchanged');
}

async function observeVideo(subscriber, source) {
  await subscriber.page.evaluate(source => {
    const { RoomEvent, Track } = window.LivekitClient;
    const pixel = document.createElement('canvas');
    pixel.width = pixel.height = 1;
    const context = pixel.getContext('2d', { willReadFrequently: true });
    const display = { element: null, presented: 0, colors: new Set(), attachment: 0 };
    const stripe = source === 'screen_share' ? document.createElement('canvas').getContext('2d', { willReadFrequently: true }) : null;
    if (stripe) {
      stripe.canvas.width = 96;
      stripe.canvas.height = 1;
    }
    if (source) (window.fixtureVideos ??= {})[source] = display;
    else window.fixtureVideo = display;
    window.fixtureRoom.on(RoomEvent.TrackSubscribed, (track, publication) => {
      if (track.kind !== Track.Kind.Video || (source && publication.source !== source)) return;
      const element = track.attach();
      element.muted = true;
      element.autoplay = true;
      element.playsInline = true;
      display.element?.remove();
      document.body.append(element);
      display.element = element;
      display.presented = 0;
      display.lastFrame = null;
      display.colors.clear();
      display.attachment++;
      const observe = (_now, metadata) => {
        if (display.element !== element) return;
        context.drawImage(element, 0, 0, 1, 1);
        const [red, , blue] = context.getImageData(0, 0, 1, 1).data;
        display.colors.add(red > blue ? 'red' : 'blue');
        display.presented++;
        const { rtpTimestamp: timestamp, width, height, receiveTime, presentationTime, processingDuration } = metadata;
        if (stripe && width >= 120 && height >= 96) {
          stripe.drawImage(element, 32, 72, 96, 1, 0, 0, 96, 1);
          const bytes = stripe.getImageData(0, 0, 96, 1).data;
          let contrast = 0;
          for (let x = 3; x < 96; x += 12) contrast += bytes[x * 4] - bytes[(x + 6) * 4];
          display.screenBandContrast = contrast / 8;
        }
        const streak = display.lastFrame?.width === width && display.lastFrame.height === height
          ? display.lastFrame.streak + 1 : 1;
        display.lastFrame = { at: Date.now(), timestamp, width, height, streak,
          browserReceiveToPresentMs: receiveTime == null ? null : presentationTime - receiveTime,
          decodeMs: processingDuration == null ? null : processingDuration * 1000 };
        element.requestVideoFrameCallback(observe);
      };
      element.requestVideoFrameCallback(observe);
    });
  }, source);
}

async function verifyShareCoexist([publisher, subscriber], engine) {
  const sources = [{ source: 'camera', width: 640, height: 360, rate: 180000 },
    { source: 'screen_share', width: 1280, height: 720, rate: 320000 }];
  for (const { source } of sources) await observeVideo(subscriber, source);
  for (const format of sources) {
    const sid = await publisher.page.evaluate(async ({ source, width, height, rate, priority }) => {
      const canvas = document.createElement('canvas');
      canvas.width = width;
      canvas.height = height;
      const ctx = canvas.getContext('2d');
      const share = source === 'screen_share';
      const repeatTexture = priority && new Uint8Array(width * height / 16);
      if (repeatTexture) {
        let seed = 1741;
        for (let i = 0; i < repeatTexture.length; i++) {
          seed = (Math.imul(seed, 1664525) + 1013904223) | 0;
          repeatTexture[i] = seed >>> 24;
        }
      }
      const texture = priority && document.createElement('canvas');
      if (texture) {
        texture.width = width / 4;
        texture.height = height / 4;
        const tile = texture.getContext('2d');
        const pixels = tile.createImageData(texture.width, texture.height);
        for (let i = 0; i < repeatTexture.length; i++) {
          pixels.data.set([repeatTexture[i], repeatTexture[i], repeatTexture[i], 255], i * 4);
        }
        tile.putImageData(pixels, 0, 0);
      }
      let frame = 0;
      const draw = () => {
        ctx.fillStyle = share ? '#eeeeee' : frame % 8 < 4 ? '#b72d28' : '#2d38b7';
        ctx.fillRect(0, 0, width, height);
        if (texture) {
          ctx.globalAlpha = share ? 0.28 : 0.52;
          const inset = (frame * 4) % (width / 8);
          ctx.drawImage(texture, -inset, height / 3, width + inset, height / 2);
          ctx.globalAlpha = 1;
        }
        if (share) {
          for (let x = 32; x < 128; x += 6) {
            ctx.fillStyle = (x - 32) % 12 === 0 ? '#ffffff' : '#000000';
            ctx.fillRect(x, 48, 6, 64);
          }
        }
        ctx.fillStyle = share ? '#163050' : '#ffffff';
        ctx.fillRect(frame++ * 8 % (width - 100), height / 2, 90, 30);
      };
      draw();
      const track = canvas.captureStream(12).getVideoTracks()[0];
      const timer = setInterval(draw, 83);
      track.addEventListener('ended', () => clearInterval(timer), { once: true });
      const encoding = { maxBitrate: priority ? (share ? 155000 : 215000) : rate, maxFramerate: 12 };
      const lowLayer = priority && [new window.LivekitClient.VideoPreset(width / 2, height / 2, share ? 65000 : 45000, 12)];
      const publication = await window.fixtureRoom.localParticipant.publishTrack(track, {
        source, videoCodec: 'vp8', backupCodec: false, simulcast: priority,
        videoEncoding: encoding, screenShareEncoding: encoding, degradationPreference: 'maintain-resolution',
        ...(priority ? { videoSimulcastLayers: lowLayer, screenShareSimulcastLayers: lowLayer } : {}),
      });
      return publication.trackSid;
    }, { ...format, priority: withSharePriority });
    await subscriber.page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
      .some(peer => peer.trackPublications.has(sid)), sid, { timeout: 5000 });
    await subscriber.page.evaluate(sid => {
      const peer = [...window.fixtureRoom.remoteParticipants.values()].find(peer => peer.trackPublications.has(sid));
      peer.trackPublications.get(sid).setSubscribed(true);
    }, sid);
  }
  const sample = async () => Object.fromEntries(await Promise.all([
    ...sources.map(async ({ source }) => [source, await videoStats(subscriber.page, source)]),
    audioStats(subscriber.page).then(audio => ['audio', audio]),
  ]));
  let before;
  const startupAt = performance.now();
  for (const deadline = startupAt + 10000; performance.now() < deadline; await sleep(75)) {
    before = await sample();
    if (sources.every(({ source, width, height }) => before[source].lastFrame?.width === width &&
      before[source].lastFrame?.height === height && before[source].presented >= 6)) break;
  }
  const startupMs = Math.ceil(performance.now() - startupAt);
  const linkBefore = subscriber.weakLink?.snapshot();
  const windowAt = performance.now();
  await sleep(3000);
  const after = await sample();
  const windowMs = Math.ceil(performance.now() - windowAt);
  const linkAfter = subscriber.weakLink?.snapshot();
  const video = sources.map(({ source, width, height }) => {
    const prior = before[source];
    const next = after[source];
    return { source, width: next.lastFrame?.width, height: next.lastFrame?.height, ssrc: next.primary,
      frames: next.presented - prior.presented, frozeMs: next.freezesMs - prior.freezesMs,
      passed: next.lastFrame?.width === width && next.lastFrame.height === height &&
        prior.lastFrame?.width === width && prior.lastFrame?.height === height && next.primary === prior.primary &&
        next.presented - prior.presented >= 12 };
  });
  const audioSamples = after.audio.samples - before.audio.samples;
  const contrast = after.screen_share.screenBandContrast;
  const upstream = await publisherLayers(publisher.page);
  const passed = video.every(track => track.passed && track.ssrc > 0) && video[0].ssrc !== video[1].ssrc &&
    contrast >= 100 && audioSamples >= 24000 && after.audio.playing && after.audio.toneDb > -65 &&
    after.audio.inboundIds.join(',') === before.audio.inboundIds.join(',') &&
    (!linkBefore || withSharePriority || linkAfter.download.randomDrops > linkBefore.download.randomDrops);
  console.log(`R1_V1_SHARE_COEXIST engine=${engine} ${JSON.stringify({ startupMs, windowMs, video,
    audioSamples, contrast, linkBefore, linkAfter, upstream, before, after, passed })}`);
  return withSharePriority && passed
    ? verifySharePriority({ publisher, subscriber, engine, sample, initial: after })
    : passed;
}

async function verifySharePriority({ publisher, subscriber, engine, sample, initial }) {
  let passed = true;
  for (const [phase, cap, cameraWidth] of [['down', 240000, 320], ['up', 2000000, 640]]) {
    const changedAt = Date.now();
    subscriber.weakLink.setDownloadRate(cap);
    const linkBefore = subscriber.weakLink.snapshot();
    const satisfies = current => current.camera.lastFrame?.width === cameraWidth &&
      current.screen_share.lastFrame?.width === 1280 && current.screen_share.screenBandContrast >= 100;
    let before;
    let shareDropped = false;
    while (Date.now() - changedAt < 12000) {
      before = await sample();
      if (before.screen_share.lastFrame?.width !== 1280) shareDropped = true;
      if (satisfies(before) && before.camera.lastFrame.at >= changedAt) break;
      await sleep(90);
    }
    const reachedMs = Date.now() - changedAt;
    const matched = satisfies(before) && before.camera.lastFrame.at >= changedAt;
    for (const end = performance.now() + 3000; performance.now() < end; await sleep(100)) {
      const current = await sample();
      if (current.screen_share.lastFrame?.width !== 1280) shareDropped = true;
    }
    const after = await sample();
    const cameraFrames = after.camera.presented - before.camera.presented;
    const sharedFrames = after.screen_share.presented - before.screen_share.presented;
    const audioSamples = after.audio.samples - before.audio.samples;
    const upstream = await publisherLayers(publisher.page);
    const encodedWidths = new Set(upstream.layers.filter(layer => layer.frames > 0).map(layer => layer.width));
    const linkAfter = subscriber.weakLink.snapshot();
    const valid = matched && !shareDropped && satisfies(after) && after.camera.primary === initial.camera.primary &&
      after.screen_share.primary === initial.screen_share.primary && cameraFrames >= 12 && sharedFrames >= 12 &&
      after.audio.playing && after.audio.toneDb > -65 && audioSamples >= 24000 &&
      after.audio.inboundIds.join(',') === initial.audio.inboundIds.join(',') &&
      [320, 640, 1280].every(width => encodedWidths.has(width)) && linkAfter.download.bitsPerSecond === cap;
    passed &&= valid;
    console.log(`R1_V1_SHARE_PRIORITY engine=${engine} ${JSON.stringify({ phase, cap, reachedMs, matched, shareDropped,
      cameraFrames, sharedFrames, audioSamples, valid, upstream, before, after, linkBefore, linkAfter })}`);
  }
  return passed;
}

async function verifyVideo([publisher, subscriber, observer], engine) {
  if (withShareCoexist) return verifyShareCoexist([publisher, subscriber], engine);
  const source = withShare ? 'screen_share' : 'camera';
  const videoCodec = withH264 ? 'h264' : 'vp8';
  const adaptive = Boolean(observer);
  const simulcast = withSimulcast || adaptive;
  const width = simulcast ? 640 : 320;
  const height = simulcast ? 360 : 240;
  await observeVideo(subscriber);
  if (observer) await observeVideo(observer);
  const publish = () => publisher.page.evaluate(async ({ source, videoCodec, width, height, simulcast, adaptive }) => {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext('2d');
    const texture = document.createElement('canvas');
    texture.width = 80;
    texture.height = 45;
    const textureContext = texture.getContext('2d');
    const noise = textureContext.createImageData(texture.width, texture.height);
    let random = 35741;
    let frame = 0;
    const draw = () => {
      ctx.fillStyle = Math.floor(frame / 5) % 2 ? '#bf2030' : '#2040bf';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      if (adaptive) {
        for (let pixel = 0; pixel < noise.data.length; pixel += 4) {
          random = (Math.imul(random, 1664525) + 1013904223) | 0;
          noise.data[pixel] = noise.data[pixel + 1] = noise.data[pixel + 2] = random >>> 24;
          noise.data[pixel + 3] = 255;
        }
        textureContext.putImageData(noise, 0, 0);
        ctx.globalAlpha = 0.45;
        ctx.drawImage(texture, 0, 0, width, Math.floor(height * 0.55));
        ctx.globalAlpha = 1;
      }
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(frame * 7 % canvas.width, 16, 16, 24);
      frame++;
    };
    draw();
    const track = canvas.captureStream(15).getVideoTracks()[0];
    window.fixtureVisual = { track, framesDrawn: 1, timer: setInterval(() => {
      draw();
      window.fixtureVisual.framesDrawn++;
    }, 66) };
    return await Promise.race([
      window.fixtureRoom.localParticipant.publishTrack(
        track,
        { source, videoCodec, simulcast, backupCodec: false, ...(simulcast ? {
          videoEncoding: { maxBitrate: adaptive ? 240_000 : 500_000, maxFramerate: 15 },
          videoSimulcastLayers: [new window.LivekitClient.VideoPreset(320, 180, adaptive ? 80_000 : 120_000, 15)],
        } : {}) },
      ).then(publication => publication.trackSid),
      new Promise((_, reject) => setTimeout(() => reject(new Error(`SDK ${source} publish timed out`)), 10_500)),
    ]);
  }, { source, videoCodec, width, height, simulcast, adaptive }).catch(async error => {
    const sdp = await publisher.page.evaluate(() => window.fixtureSdp);
    throw Error(`${engine} ${source} publish failed: ${error.message}, signals=${publisher.capture.frames.join(',')}, SDP errors=${JSON.stringify(sdp)}`);
  });
  const waitForPublication = (sid, exists) => subscriber.page.waitForFunction(
    ({ sid, exists }) => [...window.fixtureRoom.remoteParticipants.values()]
      .some(participant => participant.trackPublications.has(sid)) === exists,
    { sid, exists }, { timeout: 4000 },
  );
  let sid = await publish();
  assert.match(sid, /^TR_/);
  await waitForPublication(sid, true);
  assert.equal((await videoStats(subscriber.page)).received, 0, `${engine} ${source} leaked before subscription`);
  const subscribe = value => subscriber.page.evaluate(({ sid, value }) => {
    const participant = [...window.fixtureRoom.remoteParticipants.values()]
      .find(entry => entry.trackPublications.has(sid));
    participant.trackPublications.get(sid).setSubscribed(value);
  }, { sid, value });
  const play = async attachment => {
    await subscribe(true);
    await subscriber.page.waitForFunction(count => window.fixtureVideo.attachment >= count,
      attachment, { timeout: 5000 });
    let sample;
    for (const end = performance.now() + (adaptive ? 8000 : 4500); performance.now() < end;) {
      sample = await videoStats(subscriber.page);
      if (sample.frames >= 6 && sample.keyframes > 0 &&
          sample.mime === `video/${videoCodec}` && sample.presented >= 6 && sample.changed === 2 &&
          sample.width === width && sample.height === height) {
        if (h264Format) {
          const format = Object.fromEntries(sample.fmtp.split(';').map(field => field.trim().split('=')));
          assert.equal(format['profile-level-id'], h264Format[0]);
          assert.equal(format['packetization-mode'], h264Format[1]);
        }
        if (publisher.feedback && subscriber.feedback) await logVideoRtp(engine, publisher, subscriber, sample);
        return { frames: sample.frames, presented: sample.presented, fmtp: sample.fmtp };
      }
      await new Promise(resolve => setTimeout(resolve, 75));
    }
    if (publisher.feedback && subscriber.feedback) {
      await logVideoRtp(engine, publisher, subscriber, sample);
      console.log(`R1_V1_FEEDBACK_VIDEO_STALL engine=${engine} ${JSON.stringify({ publisher: publisher.feedback.snapshot(),
        subscriber: subscriber.feedback.snapshot() })}`);
    }
    throw Error(`${engine} missing decoded and presented ${videoCodec}: ${JSON.stringify({ viewer: sample,
      publisher: await videoStats(publisher.page) })}`);
  };
  const startPli = (await videoStats(publisher.page)).pli;
  const initial = await play(1);
  if (observer) {
    await verifyAdaptiveLayers(engine, sid, publisher, subscriber, observer);
    return;
  }
  if (withSimulcast) await verifyLayerSettings(engine, sid, publisher, subscriber, await videoStats(subscriber.page));
  if (subscriber.wire) await verifyRtxLoss(subscriber, engine);
  if (publisher.wire) await verifyRtxUplink(publisher, subscriber, engine);
  if (source === 'screen_share') {
    const cid = 'r1-second-screen-share';
    const request = new AddTrackRequest({ cid, type: TrackType.VIDEO, source: TrackSource.SCREEN_SHARE });
    await subscriber.page.evaluate(value => window.fixtureRoom.engine.client.sendAddTrack(value), request);
    for (const end = performance.now() + 3000; performance.now() < end && !subscriber.capture.trackResponses.has(cid);) {
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    assert.equal(subscriber.capture.trackResponses.get(cid), RequestResponse_Reason.LIMIT_EXCEEDED,
      `${engine} must reject a second room screen grant`);
  }
  await subscribe(false);
  const sending = (await videoStats(publisher.page)).sent;
  let stopped = false;
  for (const end = performance.now() + 4500; performance.now() < end;) {
    const before = await videoStats(subscriber.page);
    await new Promise(resolve => setTimeout(resolve, 850));
    const after = await videoStats(subscriber.page);
    if (after.received === before.received || after.received === 0) {
      stopped = true;
      break;
    }
  }
  assert.ok(stopped, `${engine} continued forwarding after unsubscribe`);
  assert.ok((await videoStats(publisher.page)).sent > sending);
  const replay = await play(2);
  const pli = (await videoStats(publisher.page)).pli - startPli;
  if (engine === 'rust') assert.ok(pli > 0, `the ${source} received no RTCP PLI`);
  await publisher.page.evaluate(async () => {
    const { track, timer } = window.fixtureVisual;
    await window.fixtureRoom.localParticipant.unpublishTrack(track, true);
    clearInterval(timer);
  });
  await waitForPublication(sid, false);
  const old = sid;
  sid = await publish();
  assert.match(sid, /^TR_/);
  assert.notEqual(sid, old);
  await waitForPublication(sid, true);
  const replacement = await play(3);
  if (subscriber.wire && engine === 'rust') await verifyRtxLoss(subscriber, engine, true);
  console.log(`R1_V1_${videoCodec.toUpperCase()} engine=${engine} source=${source} initial=${JSON.stringify(initial)} replay=${JSON.stringify(replay)} replacement=${JSON.stringify(replacement)} width=${width} height=${height} motion=true unsubscribeRtpStopped=true publisherPli=${pli}`);
}

async function logVideoRtp(engine, publisher, subscriber, viewer) {
  const { uplink } = await videoStats(publisher.page);
  const upstream = publisher.feedback.stream('upload', uplink.primary, uplink.primaryPt);
  const downstream = subscriber.feedback.stream('download', viewer?.primary, viewer?.primaryPt);
  console.log(`R1_V1_VIDEO_RTP engine=${engine} ${JSON.stringify({ upstream, downstream, encoder: uplink })}`);
}

async function negotiatedRtxFormat(page, { primary, primaryPt }, engine, direction) {
  const format = await page.evaluate(({ primary, primaryPt, direction }) => {
    const peer = window.fixturePeers[0];
    const sdp = direction === 'uplink' ? peer.currentLocalDescription.sdp : peer.currentRemoteDescription.sdp;
    const lines = sdp.split(/\r?\n/);
    const fid = lines.find(line => line.startsWith(`a=ssrc-group:FID ${primary} `));
    const rtx = Number(fid?.split(/\s+/).at(-1));
    const assoc = lines.map(line => line.match(/^a=fmtp:(\d+)\s+apt=(\d+)(?:\s|;|$)/))
      .find(match => match && Number(match[2]) === primaryPt);
    return { primary, primaryPt, rtx, rtxPt: assoc ? Number(assoc[1]) : null };
  }, { primary, primaryPt, direction });
  assert.ok(format.primary && format.rtx && format.rtxPt, `${engine} must negotiate an RTX payload type and FID SSRC (${direction})`);
  assert.notEqual(format.primary, format.rtx);
  return format;
}

async function verifyRtxLoss({ page, wire }, engine, holdRepairs = false) {
  const before = await videoStats(page);
  const format = await negotiatedRtxFormat(page, before, engine, 'downlink');
  wire.arm(format, { holdRepairs });
  for (const end = performance.now() + 5500; performance.now() < end; await sleep(65)) {
    const after = await videoStats(page);
    const trace = wire.snapshot();
    if (trace.dropped && trace.repairs && after.nacks > before.nacks && (holdRepairs || after.presented >= before.presented + 8)) {
      console.log(`R1_V1_RTX engine=${engine} ${JSON.stringify({ dropped: trace.dropped, repairs: trace.repairs,
        nacks: after.nacks - before.nacks, presented: after.presented - before.presented, holdRepairs })}`);
      return;
    }
  }
  assert.fail(`${engine} did not repair the real drop: ${JSON.stringify({ wire: wire.snapshot(), before, after: await videoStats(page) })}`);
}

async function verifyRtxUplink({ page, wire }, subscriber, engine) {
  const before = (await videoStats(page)).uplink;
  const viewerBefore = await videoStats(subscriber.page);
  const format = await negotiatedRtxFormat(page, before, engine, 'uplink');
  wire.arm(format, { direction: 'uplink' });
  for (const end = performance.now() + 6500; performance.now() < end; await sleep(65)) {
    const trace = wire.snapshot();
    const after = (await videoStats(page)).uplink;
    const viewer = await videoStats(subscriber.page);
    if (trace.dropped && trace.repairs && after.nacks > before.nacks && viewer.presented >= viewerBefore.presented + 8) {
      console.log(`R1_V1_RTX_UPLINK engine=${engine} ${JSON.stringify({ dropped: trace.dropped, repairs: trace.repairs,
        nacksAtPublisher: after.nacks - before.nacks, presented: viewer.presented - viewerBefore.presented })}`);
      return;
    }
  }
  assert.fail(`${engine} did not request recovery of the real uplink drop: ${JSON.stringify({ wire: wire.snapshot(), before,
    after: (await videoStats(page)).uplink, viewer: await videoStats(subscriber.page) })}`);
}

async function startTurnFeedback(engine, [publisher, subscriber]) {
  if (!subscriber.feedback) return;
  const extensions = await Promise.all([publisher, subscriber].map(peer => peer.page.evaluate(() => {
    const sdp = window.fixturePeers[0].currentRemoteDescription.sdp;
    return [...new Set([...sdp.matchAll(/^a=extmap:(\d+)(?:\/\S+)?\s+http:\/\/www\.ietf\.org\/id\/draft-holmer-rmcat-transport-wide-cc-extensions-01\s*$/gm)]
      .map(match => Number(match[1])))];
  })));
  console.log(`R1_V1_TWCC_NEGOTIATED engine=${engine} ${JSON.stringify({ publisher: extensions[0], subscriber: extensions[1] })}`);
  if (withTwcc && engine === 'rust') assert.ok(extensions.every(ids => ids.length > 0), 'both real Rust answers must negotiate transport-wide feedback');
  publisher.feedback?.start(extensions[0]);
  subscriber.feedback.start(extensions[1]);
}

async function observeWeakTurn(engine, [publisher, subscriber]) {
  const { page, weakLink, feedback, turnUrl } = subscriber;
  if (!weakLink) return;
  const sample = async () => {
    const [audio, video] = await Promise.all([audioStats(page), videoStats(page)]);
    return { audio, video };
  };
  const start = await sample();
  await sleep(2000);
  const before = await sample();
  const steady = { audioSamples: before.audio.samples - start.audio.samples,
    concealed: before.audio.concealed - start.audio.concealed, presented: before.video.presented - start.video.presented,
    freezesMs: before.video.freezesMs - start.video.freezesMs, width: before.video.width, height: before.video.height };
  const beforeLink = weakLink.snapshot();
  console.log(`R1_V1_WEAK_STEADY engine=${engine} ${JSON.stringify({ seed: weakTurnSeed, profile: weakTurnProfile,
    steady, path: await assertTurnPath(page, turnUrl), link: beforeLink })}`);
  assert.ok(steady.audioSamples > 0 && steady.presented > 0 && before.audio.playing);
  assert.ok(beforeLink.upload.randomDrops > 0 && beforeLink.download.randomDrops > 0, 'both link directions must incur real loss');
  if (feedback) {
    const reports = { publisher: publisher.feedback.snapshot(), subscriber: feedback.snapshot() };
    console.log(`R1_V1_FEEDBACK_WIRE engine=${engine} ${JSON.stringify(reports)}`);
    if (engine === 'rust') {
      if (withTwcc) {
        assert.ok(reports.publisher.upload.sequenceChanges > 10 && reports.publisher.download.twcc > 0 &&
          reports.subscriber.download.sequenceChanges > 10 && reports.subscriber.upload.twcc > 0,
        'the uplink and downlink must both carry numbered RTP and actual transport feedback');
      }
      assert.ok(reports.publisher.upload.senderReports > 0 && reports.subscriber.download.senderReports > 0 &&
        reports.publisher.download.receiverReports > 0 && reports.subscriber.upload.receiverReports > 0,
      'the peers must exchange actual sender and receiver reports');
    }
  }

  const burstMs = 600;
  const burstStart = performance.now();
  weakLink.interruptDownload(burstMs);
  await sleep(burstMs + 150);
  const quiet = await sample();
  let after;
  let recovered = false;
  while (performance.now() - burstStart < 12_000) {
    after = await sample();
    recovered = after.audio.inboundIds.join(',') === before.audio.inboundIds.join(',') &&
      after.video.primary === before.video.primary && after.audio.samples > quiet.audio.samples &&
      after.video.presented > quiet.video.presented;
    if (recovered) break;
    await sleep(75);
  }
  const afterLink = weakLink.snapshot();
  const dropped = afterLink.download.burstDrops - beforeLink.download.burstDrops;
  const source = await videoStats(publisher.page);
  if (subscriber.feedback) await logVideoRtp(engine, publisher, subscriber, after?.video);
  console.log(`R1_V1_WEAK_BURST engine=${engine} ${JSON.stringify({ seed: weakTurnSeed, burstMs, dropped, recovered,
    recoveryUpperMs: Math.ceil(performance.now() - burstStart), before, quiet, after, source: { pli: source.pli, ...source.uplink } })}`);
  assert.ok(recovered && dropped > 0, 'actual burst loss must be followed by new audio and video on the same tracks');
}

let trusted;
let go;
let rust;
try {
  go = await relay(endpoints.goA);
  rust = await relay(endpoints.rustA);
  trusted = await launchWithTurnFixtureTrust(chromium, {
    executablePath: process.env.SYNCWAVE_RTC_R1_CHROMIUM,
    timeout: 10000,
    args: ['--allow-loopback-in-peer-connection', '--host-resolver-rules=MAP turn.syncwave.test 127.0.0.1', '--no-proxy-server'],
  }, rust.endpoint, join(certificate, 'root.cer'));
  await verifyMissingResume(trusted.browser, go.endpoint);
  await verifyMissingResume(trusted.browser, rust.endpoint);
  let goVideoPassed;
  if (!goAdaptiveReference) {
    const goPeers = await joinBoth(trusted.browser, go.endpoint, 'go');
    await startTurnFeedback('go', goPeers);
    if (withOpus) await verifyBidirectionalOpus(goPeers, 'go');
    if (withResume) await verifySoftResume(goPeers, 'go');
    if (withVp8 || withShare || withH264) goVideoPassed = await verifyVideo(goPeers, 'go');
    await logTurnMedia('go', goPeers);
    if (!withShareCoexist) await observeWeakTurn('go', goPeers);
    for (const { page } of goPeers) {
      await page.evaluate(() => window.fixtureRoom.disconnect());
      await page.close();
    }
  }
  const engine = goAdaptiveReference ? 'go' : 'rust';
  const testedEndpoint = goAdaptiveReference ? go.endpoint : rust.endpoint;
  const testedPeers = await joinBoth(trusted.browser, testedEndpoint, engine);
  const [revoked, remaining] = testedPeers;
  await startTurnFeedback(engine, [revoked, remaining]);
  if (withOpus) await verifyBidirectionalOpus([revoked, remaining], engine);
  if (withRefresh) await waitForInitialExpiry(revoked, claims[0]);
  if (withResume) await verifySoftResume([revoked, remaining], engine);
  const testedVideoPassed = withVp8 || withShare || withH264 ? await verifyVideo(testedPeers, engine) : undefined;
  await logTurnMedia(engine, testedPeers);
  if (!observerToken && !withShareCoexist) await observeWeakTurn(engine, testedPeers);
  const revokedSignal = revoked.resumeSockets.at(-1) ?? revoked.capture;
  const remainingSignal = remaining.resumeSockets.at(-1) ?? remaining.capture;
  assert.equal(revokedSignal.closedAt + remainingSignal.closedAt, 0);
  console.log(`R1_V1_JOIN_READY engine=${engine} peers=${testedPeers.length} checks=real-wss,stale-sid-fallback,join-before-answer,ice,dtls,srtp,roster`);
  const input = createInterface({ input: process.stdin });
  try {
    const commands = input[Symbol.asyncIterator]();
    const reply = await commands.next();
    assert.ok(!reply.done, 'fixture must perform actual session revocation');
    const { revokedAt, revokedToken } = JSON.parse(reply.value);
    const closeAfterMs = await observedClose(revokedSignal, revokedAt, 'revocation');
    if (withRefresh) {
      const refresh = revoked.capture.refreshes.findLast(candidate => candidate.exp * 1000 > Date.now());
      assert.ok(refresh, 'the rejected refresh token must remain within its signed lifetime');
      await verifyRevokedResume(testedEndpoint, revoked.sid, refresh.token);
      console.log('R1_V1_REFRESH_REVOKED stillWithinTokenLifetime=true upgraded=false status=403');
    } else if (withResume) {
      await verifyRevokedResume(testedEndpoint, revoked.sid, revokedToken);
    }
    await remaining.page.waitForFunction(count => window.fixtureRoom.remoteParticipants.size === count &&
      window.fixtureRoom.state === 'connected', testedPeers.length - 2, { timeout: 3000 });
    if (withOpus) {
      const before = await audioStats(remaining.page);
      await new Promise(resolve => setTimeout(resolve, 850));
      const after = await audioStats(remaining.page);
      assert.ok(!after.received || after.received === before.received, 'revoked publisher RTP must stop');
      console.log('R1_V1_OPUS revokedSourceRtpStopped=true');
    }
    if (withVp8 || withShare || withH264) {
      const before = await videoStats(remaining.page);
      await new Promise(resolve => setTimeout(resolve, 850));
      const after = await videoStats(remaining.page);
      assert.ok(!after.received || after.received === before.received, 'revoked camera RTP must stop');
      console.log('R1_V1_VP8 revokedSourceRtpStopped=true');
    }
    if (remaining.wire) {
      const cutoff = revokedAt + 3000;
      await sleep(Math.max(0, cutoff - Date.now()) + 250);
      const trace = remaining.wire.snapshot();
      assert.ok(trace.lastMediaAt <= cutoff && trace.repairs > 0 && trace.holdRepairs);
      console.log(`R1_V1_RTX_REVOKED observedLastMediaMs=${trace.lastMediaAt - revokedAt} budgetMs=3000 actualHeldRepairs=${trace.repairs}`);
    }
    const heartbeatDeadline = performance.now() + 7500;
    while (!remaining.capture.frames.includes('pongResp') && performance.now() < heartbeatDeadline) {
      await new Promise(resolve => setTimeout(resolve, 75));
    }
    assert.ok(remaining.capture.frames.includes('pongResp'), 'SDK heartbeat must receive a protobuf Pong');
    assert.equal(remainingSignal.closedAt, 0);
    console.log(`R1_V1_JOIN_REVOKED closeAfterMs=${closeAfterMs} survivorRoster=${testedPeers.length - 2} survivorHeartbeat=true`);
    const outage = await commands.next();
    assert.ok(!outage.done, 'fixture must isolate the real authority');
    const { isolatedAt } = JSON.parse(outage.value);
    const isolatedCloseMs = await observedClose(remainingSignal, isolatedAt, 'authority partition');
    console.log(`R1_V1_JOIN_ISOLATED closeAfterMs=${isolatedCloseMs}`);
    if (withShareCoexist) {
      assert.deepEqual([goVideoPassed, testedVideoPassed], [true, true], 'both engines must meet the same screen and camera QoE checks');
    }
  } finally {
    input.close();
  }
} catch (error) {
  console.error(error.stack);
  throw error;
} finally {
  try { await trusted?.dispose(); }
  finally {
    web.closeAllConnections();
    await Promise.all(wireProbes.map(probe => probe.close()));
    await Promise.all(weakTurnCleanup.map(cleanup => cleanup()));
    await Promise.all([go?.close(), rust?.close(), new Promise(resolve => web.close(resolve))]);
  }
}
