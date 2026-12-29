import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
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
import { h264FrameNals, h264MainWorker, h264SpsWorker, spsFromH264Frame } from './h264-sps.mjs';

const require = createRequire(import.meta.url);
const sdkRequire = createRequire(require.resolve('livekit-client'));
const { AddTrackRequest, ClientInfo, DisconnectReason, JoinRequest, LeaveRequest_Action, ParticipantInfo_State,
  RequestResponse_Reason, SignalRequest, SignalResponse, TrackSource, TrackType, WrappedJoinRequest } = sdkRequire('@livekit/protocol');
const endpoints = JSON.parse(process.env.SYNCWAVE_RTC_PREFLIGHT_ENDPOINTS);
const tokens = [process.env.SYNCWAVE_RTC_PREFLIGHT_FIRST, process.env.SYNCWAVE_RTC_PREFLIGHT_SECOND];
const grantClaims = token => JSON.parse(Buffer.from(token.split('.')[1], 'base64url'));
const certificate = process.env.SYNCWAVE_RTC_R1_WSS_CERT_DIR;
const withOpus = process.env.SYNCWAVE_RTC_R1_WSS_OPUS === 'true';
const withDataPolicy = process.env.SYNCWAVE_RTC_R1_DATA_POLICY === 'true';
const withVp8 = process.env.SYNCWAVE_RTC_R1_WSS_VP8 === 'true';
const withSimulcast = process.env.SYNCWAVE_RTC_R1_WSS_SIMULCAST === 'true';
const observerToken = process.env.SYNCWAVE_RTC_PREFLIGHT_OBSERVER;
const withNodeCapacity = process.env.SYNCWAVE_RTC_R1_NODE_CAPACITY === 'true';
const goAdaptiveReference = process.env.SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE === 'true';
const goPartitionFirst = process.env.SYNCWAVE_RTC_R1_GO_PARTITION_FIRST === 'true';
const goSendSideBwe = process.env.SYNCWAVE_RTC_R1_GO_SEND_SIDE_BWE === 'true';
const withShare = process.env.SYNCWAVE_RTC_R1_WSS_SHARE === 'true';
const withShareCoexist = process.env.SYNCWAVE_RTC_R1_WSS_SHARE_COEXIST === 'true';
const withSharePriority = process.env.SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY === 'true';
const withShareObserver = process.env.SYNCWAVE_RTC_PREFLIGHT_SHARE_OBSERVER === 'true';
const isolateSharePublisher = process.env.SYNCWAVE_RTC_R1_ISOLATE_SHARE_PUBLISHER === 'true';
assert.ok(!isolateSharePublisher || (withShareObserver && withSharePriority));
const hasObserver = Boolean(observerToken || withShareObserver);
const shareEncoderProbeBps = Number(process.env.SYNCWAVE_RTC_R1_SHARE_ENCODER_PROBE_KBPS || 0) * 1000;
const cameraLowProbeKbps = Number(process.env.SYNCWAVE_RTC_R1_CAMERA_LOW_PROBE_KBPS || 0);
const cameraLowProbeFps = process.env.SYNCWAVE_RTC_R1_CAMERA_LOW_6FPS === 'true' ? 6 : 12;
assert.ok(cameraLowProbeKbps === 0 || (withSharePriority && Number.isInteger(cameraLowProbeKbps) &&
  cameraLowProbeKbps >= 12 && cameraLowProbeKbps <= 44));
assert.ok(cameraLowProbeFps === 12 || cameraLowProbeKbps > 0);
const withShareMotionProbe = process.env.SYNCWAVE_RTC_R1_SHARE_MOTION_PROBE === 'true';
const withShareSpeechProbe = process.env.SYNCWAVE_RTC_R1_SHARE_SPEECH_PROBE === 'true';
const withShareOpus40ms = process.env.SYNCWAVE_RTC_R1_SHARE_OPUS_40MS === 'true';
const shareScalabilityProbe = process.env.SYNCWAVE_RTC_R1_SHARE_SCALABILITY_PROBE || null;
assert.ok(!withShareMotionProbe || withSharePriority);
assert.ok(!withShareSpeechProbe || withSharePriority);
assert.ok(!withShareOpus40ms || withShareSpeechProbe);
assert.ok(!shareScalabilityProbe || (withSharePriority && ['L1T1', 'L1T2'].includes(shareScalabilityProbe)));
assert.ok(shareEncoderProbeBps === 0 || (withSharePriority && Number.isInteger(shareEncoderProbeBps) &&
  shareEncoderProbeBps >= 50000 && shareEncoderProbeBps < 155000));
const withRoomServiceMute = Boolean(process.env.SYNCWAVE_RTC_R1_ROOM_SERVICE_MUTE);
const withRoomServiceSubscriptions = Boolean(process.env.SYNCWAVE_RTC_R1_ROOM_SERVICE_SUBSCRIPTIONS);
const withRoomServiceMetadata = Boolean(process.env.SYNCWAVE_RTC_R1_ROOM_SERVICE_METADATA);
const withRoomServiceRemove = Boolean(process.env.SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE);
const withRoomServiceParticipantUpdate = Boolean(process.env.SYNCWAVE_RTC_R1_ROOM_SERVICE_PARTICIPANT_UPDATE);
const withH264 = process.env.SYNCWAVE_RTC_R1_WSS_H264 === 'true';
const withH264Sps = process.env.SYNCWAVE_RTC_R1_H264_SPS === 'true';
const withAsymmetricHigh = process.env.SYNCWAVE_RTC_R1_H264_ASYMMETRIC_HIGH === 'true';
const pionHighPublisher = process.env.SYNCWAVE_RTC_R1_PION_HIGH_PUBLISHER;
const pionHighProfile = process.env.SYNCWAVE_RTC_R1_PION_HIGH_PROFILE;
const withH264MainSource = process.env.SYNCWAVE_RTC_R1_H264_MAIN_SOURCE === 'true';
assert.ok(!withH264Sps || withH264);
assert.ok(!withAsymmetricHigh || withH264Sps);
assert.ok(!withH264MainSource || withH264Sps);
const withRtx = process.env.SYNCWAVE_RTC_R1_RTX === 'true';
const withRtxRetry = process.env.SYNCWAVE_RTC_R1_RTX_RETRY === 'true';
assert.ok(!withRtxRetry || withRtx);
const turnTransport = process.env.SYNCWAVE_R0_TURN_TRANSPORT;
const issuedTurn = process.env.SYNCWAVE_RTC_R1_USE_ISSUED_TURN === 'true';
if (issuedTurn) {
  const supplied = ['SYNCWAVE_R0_TURN_REST_SECRET', 'SYNCWAVE_RTC_R1_ISSUED_TURN_SECRET', 'SYNCWAVE_SFU_TURN_SHARED_SECRET',
    'SYNCWAVE_R0_TURN_USERNAME', 'SYNCWAVE_R0_TURN_PASSWORD'].some(name => Boolean(process.env[name]));
  assert.ok(!supplied, 'issued TURN browser fixture must use signaling credentials');
  console.log('R1_V1_ISSUED_TURN_CLIENT_SOURCE=signaling_only');
}
const fixtureTurnUrl = process.env.SYNCWAVE_R0_TURN_URL;
const weakTurnSeed = Number(process.env.SYNCWAVE_RTC_R1_WEAK_TURN_SEED ?? 0);
const withTwcc = process.env.SYNCWAVE_RTC_R1_TWCC === 'true';
const withRtcpReports = process.env.SYNCWAVE_RTC_R1_RTCP_REPORTS === 'true';
const relayOnly = turnTransport ? {
  iceTransportPolicy: 'relay',
  ...(!issuedTurn && { iceServers: [{ urls: fixtureTurnUrl,
    username: process.env.SYNCWAVE_R0_TURN_USERNAME, credential: process.env.SYNCWAVE_R0_TURN_PASSWORD }] }),
} : undefined;
const h264Format = withH264 ? (process.env.SYNCWAVE_RTC_R1_H264_FORMAT ?? '42e01f/1').split('/') : null;
const withResume = process.env.SYNCWAVE_RTC_R1_WSS_RESUME === 'true';
const withIceRestart = process.env.SYNCWAVE_RTC_R1_ICE_RESTART === 'true';
const withFullReconnect = process.env.SYNCWAVE_RTC_R1_FULL_RECONNECT === 'true';
assert.ok(!withIceRestart || (withResume && withVp8));
assert.ok(!withFullReconnect || (withOpus && withVp8));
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
  if (issuedTurn && ['join', 'reconnect'].includes(response.case)) {
    const servers = response.value.iceServers;
    assert.ok(servers.length === 1 && servers[0].urls.includes(fixtureTurnUrl), 'missing configured TURN URL');
    const [expiry, sid] = servers[0].username.split(':');
    const lifetime = Number(expiry) - Math.floor(Date.now() / 1000);
    assert.ok(sid && lifetime > 0 && lifetime <= 3600 && servers[0].credential, 'invalid issued TURN credential');
    console.log(`R1_V1_ISSUED_TURN frame=${response.case} one_hour_lifetime=true`);
  }
  if (withShare && response.case === 'requestResponse' && response.value.request.case === 'addTrack') {
    capture.trackResponses.set(response.value.request.value.cid, response.value.reason);
  }
  if ((withRefresh || withRoomServiceRemove || withRoomServiceParticipantUpdate) && response.case === 'refreshToken') {
    const { exp, nbf, sub, video } = JSON.parse(Buffer.from(response.value.split('.')[1], 'base64url'));
    capture.refreshes.push({ exp, nbf, sub, video, token: response.value });
  }
  if (withRoomServiceRemove && response.case === 'leave') capture.leaveReasons.push(response.value.reason);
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
  const shaped = weakTurnSeed && (!hasObserver || role === 'adaptive-subscriber');
  const feedback = shaped && (withTwcc || withRtcpReports)
    ? turnFeedbackObserver({
      measureDownload: withSharePriority && role.endsWith('subscriber'),
      measureFrameSide: withSharePriority ? (role === 'publisher' ? 'upload' : 'download') : undefined,
    }) : null;
  if (shaped) {
    const relay = /^turn:127\.0\.0\.1:(\d+)\?transport=udp$/.exec(relayOnly.iceServers[0].urls);
    assert.ok(relay, 'the shaped link requires the isolated Pion TURN/UDP endpoint');
    const seed = role === 'publisher' ? weakTurnSeed : weakTurnSeed ^ 0x26eb018a;
    weakLink = await startWeakTurnLink({ after: callback => weakTurnCleanup.push(callback) },
      Number(relay[1]), seed, role, undefined, feedback?.observe, hasObserver || withSharePriority ? 0 : undefined);
    rtcConfig = { ...relayOnly, iceServers: [{ ...relayOnly.iceServers[0], urls: `turn:127.0.0.1:${weakLink.port}?transport=udp` }] };
  }
  const capture = { frames: [], closedAt: 0, origin: null, activeParticipants: new Set(), participantStates: new Map(),
    refreshes: [], leaveReasons: [], trackResponses: new Map() };
  if (hasObserver) capture.participantTracks = new Map();
  const resumeSockets = [];
  let heldSignal;
  const holdNextSignal = () => {
    assert.equal(heldSignal, undefined);
    const entered = Promise.withResolvers();
    const proceed = Promise.withResolvers();
    heldSignal = { entered, proceed };
    return { entered: entered.promise, release: proceed.resolve };
  };
  if (withResume || withFullReconnect || withNodeCapacity || withRoomServiceMetadata || withRoomServiceParticipantUpdate || withShareObserver || wire) await page.routeWebSocket(url => new URL(url).pathname === '/rtc/v1', async client => {
    if (heldSignal) {
      const gate = heldSignal;
      heldSignal = undefined;
      gate.entered.resolve();
      await gate.proceed.promise;
    }
    const server = client.connectToServer();
    const route = { client, server, frames: [], closedAt: 0 };
    resumeSockets.push(route);
    capture.closedAt = 0;
    capture.origin = new URL(client.url()).origin;
    server.onMessage(message => {
      if (Buffer.isBuffer(message)) {
        route.frames.push(`server:${observeResponse(capture, message)}`);
        if (wire || withFullReconnect) {
          const signal = SignalResponse.fromBinary(message);
          const reply = signal.message;
          if (withFullReconnect && reply.case === 'leave') route.leave = reply.value;
          if (wire && (reply.case === 'answer' || reply.case === 'offer')) {
            reply.value.sdp = wire.rewriteSdp(reply.value.sdp);
            message = Buffer.from(signal.toBinary());
          } else if (wire && reply.case === 'trickle' && reply.value.candidateInit) {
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
  await page.addInitScript(({ h264Format, withRtx, spsWorker, mainWorker, useHighSendLevel, captureAccessUnits, withShareOpus40ms }) => {
    const NativePeer = window.RTCPeerConnection;
    window.fixturePeers = [];
    window.fixtureSdp = [];
    if (spsWorker) window.fixtureH264Sps = [];
    if (captureAccessUnits) window.fixtureH264AccessUnits = [];
    if (mainWorker) {
      const installed = new WeakSet();
      window.fixtureInstallH264Main = sender => {
        if (!sender || !window.fixtureH264MainFrames?.length) return false;
        if (installed.has(sender)) return true;
        const url = URL.createObjectURL(new Blob([mainWorker], { type: 'text/javascript' }));
        const worker = new Worker(url);
        URL.revokeObjectURL(url);
        worker.onmessage = ({ data }) => { window.fixtureMainWorkerError = data; };
        sender.transform = new RTCRtpScriptTransform(worker, { frames: window.fixtureH264MainFrames });
        installed.add(sender);
        return true;
      };
    }
    window.RTCPeerConnection = class extends NativePeer {
      constructor(config) {
        super(config);
        window.fixturePeers.push(this);
        if (spsWorker) {
          this.addEventListener('track', ({ receiver, track }) => {
            if (track.kind !== 'video' || receiver.transform) return;
            const url = URL.createObjectURL(new Blob([spsWorker], { type: 'text/javascript' }));
            const worker = new Worker(url);
            worker.addEventListener('message', ({ data }) => {
              if (data.encoded) window.fixtureH264AccessUnits.push(data.encoded);
              else window.fixtureH264Sps.push(data);
            });
            URL.revokeObjectURL(url);
            receiver.transform = new RTCRtpScriptTransform(worker, { captureAccessUnits });
          });
        }
      }

      addTransceiver(track, options) {
        const transceiver = super.addTransceiver(track, options);
        if (h264Format && (track === 'video' || track?.kind === 'video')) {
          const [profile, mode] = useHighSendLevel ? ['640033', '1'] : h264Format;
          const available = useHighSendLevel ? RTCRtpSender.getCapabilities('video').codecs : RTCRtpReceiver.getCapabilities('video').codecs;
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
          if (mainWorker && track?.kind === 'video') window.fixtureInstallH264Main(transceiver.sender);
        }
        return transceiver;
      }

      async setRemoteDescription(description) {
        if (withShareOpus40ms && description.type === 'answer') {
          const sections = description.sdp.split(/(?=^m=)/m);
          const sdp = sections.map(section => {
            if (!/^m=audio [1-9]/.test(section) || /^a=(?:sendonly|inactive)\r?$/m.test(section)) return section;
            return section.replace(/^a=ptime:\d+\r?\n/gm, '')
              .replace(/^(a=rtpmap:\d+ opus\/48000\/2)(\r?\n)/im, '$1$2a=ptime:40$2');
          }).join('');
          description = { type: description.type, sdp };
        }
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
  }, { h264Format, withRtx, spsWorker: withH264Sps ? h264SpsWorker : null,
    mainWorker: withH264MainSource && role === 'publisher' ? h264MainWorker : null,
    useHighSendLevel: withAsymmetricHigh && role === 'publisher', captureAccessUnits: Boolean(pionHighPublisher) && role === 'subscriber',
    withShareOpus40ms });
  await page.goto(`http://127.0.0.1:${web.address().port}/`);
  await page.addScriptTag({ path: require.resolve('livekit-client') });
  const url = endpoint.href.replace('https:', 'wss:');
  const joined = await page.evaluate(async ({ url, token, rtcConfig, autoSubscribe }) => {
    const room = new window.LivekitClient.Room({ singlePeerConnection: true });
    try {
      await room.connect(url, token, { autoSubscribe, websocketTimeout: 4000, rtcConfig });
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
  }, { url, token, rtcConfig, autoSubscribe: withFullReconnect });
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
  const turnUrl = issuedTurn ? fixtureTurnUrl : rtcConfig?.iceServers[0].urls;
  if (relayOnly) await assertTurnPath(page, turnUrl);
  return { page, capture, sid: joined.sid, resumeSockets, holdNextSignal, wire, weakLink, feedback, turnUrl };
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
  if (withTwcc && withOpus && peers.every(peer => peer.feedback)) {
    const audio = await Promise.all(peers.map(async ({ page, feedback }) => {
      const { inboundSsrcs } = await audioStats(page);
      return { numbered: inboundSsrcs.reduce((total, ssrc) => total + feedback.numberedFor('download', ssrc), 0),
        returnedFeedback: feedback.snapshot().upload.twcc };
    }));
    console.log(`R1_V1_TURN_AUDIO_TWCC engine=${engine} ${JSON.stringify(audio)}`);
  }
}

async function joinBoth(browser, endpoint, engine, grants, observerGrant) {
  const adaptive = observerGrant && !withNodeCapacity && engine === (goAdaptiveReference ? 'go' : 'rust');
  // The fixed-port loss proxy stays on the receiving endpoint during the publisher's ICE restart.
  const one = await browserJoin(publisherTrusted?.browser ?? browser, endpoint, grants[0], grantClaims(grants[0]), 'publisher',
    withRtx && !withRoomServiceParticipantUpdate);
  const two = await browserJoin(browser, endpoint, grants[1], grantClaims(grants[1]),
    adaptive ? 'adaptive-subscriber' : 'subscriber', withRtx);
  const peers = [one, two];
  if (adaptive) peers.push(await browserJoin(observerTrusted?.browser ?? browser, endpoint,
    observerGrant, grantClaims(observerGrant), 'observer'));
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
  const activeAtDeadline = observedActive();
  if (!activeAtDeadline) {
    const elapsedMs = Math.ceil(performance.now() - rosterStart);
    const roster = peers.map(peer => ({
      localState: peer.capture.participantStates.get(peer.sid),
      remote: peers.filter(other => peer !== other).map(other => ({
        state: peer.capture.participantStates.get(other.sid),
        observedActive: peer.capture.activeParticipants.has(other.sid),
      })),
      recentFrameTypes: peer.capture.frames.slice(-12),
    }));
    const connections = await Promise.all(peers.map(peer => peer.page.evaluate(() => window.fixturePeers.map(connection => ({
      connection: connection.connectionState, ice: connection.iceConnectionState, signaling: connection.signalingState,
    }))).catch(error => ({ unavailable: error.name }))));
    console.log(`R1_V1_ROSTER_FAILURE engine=${engine} ${JSON.stringify({ elapsedMs, roster, connections })}`);
  }
  assert.ok(activeAtDeadline, 'all SDKs must observe their remote participants as ACTIVE after the real DTLS handshake');
  return peers;
}

function makeJoinUrl(endpoint, participantSid, token) {
  const joinRequest = new JoinRequest({ clientInfo: new ClientInfo({ protocol: 20 }), reconnect: Boolean(participantSid), participantSid }).toBinary();
  const encoded = Buffer.from(new WrappedJoinRequest({ joinRequest }).toBinary()).toString('base64')
    .replaceAll('+', '-').replaceAll('/', '_');
  const url = new URL('/rtc/v1', endpoint.href);
  url.search = new URLSearchParams({ access_token: token, join_request: encoded }).toString();
  return url;
}

async function handshakeStatus(url, upgrade = true) {
  const ca = await readFile(join(certificate, 'root.pem'));
  return new Promise((resolve, reject) => {
    const probe = tlsRequest({
      host: '127.0.0.1', port: url.port, path: url.pathname + url.search, servername: url.hostname, ca,
      headers: upgrade ? {
        Connection: 'Upgrade', Upgrade: 'websocket', 'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': randomBytes(16).toString('base64'),
      } : undefined,
    }, response => {
      resolve(response.statusCode);
      response.resume();
    });
    probe.once('upgrade', (_response, socket) => { socket.destroy(); resolve(101); });
    probe.once('error', reject);
    probe.setTimeout(4000, () => probe.destroy(new Error('media handshake timed out')));
    probe.end();
  });
}

async function verifyRevokedResume(endpoint, sid, token) {
  const status = await handshakeStatus(makeJoinUrl(endpoint, sid, token));
  assert.equal(status, 403, 'real WSS resume with an otherwise-valid grant must be denied after revocation');
  console.log('R1_V1_RESUME_REVOKED successfulUpgrade=false status=403');
}

async function verifyMissingResume(browser, endpoint) {
  const page = await browser.newPage();
  try {
    await page.goto(`http://127.0.0.1:${web.address().port}/`);
    const url = makeJoinUrl(endpoint, 'PA_missing', tokens[0]);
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

async function observeReceiverCutoff(sample, startedAt, label) {
  assert.ok(Number.isSafeInteger(startedAt));
  await sleep(Math.max(0, startedAt + 2600 - Date.now()));
  const before = await sample();
  const beforeMs = Date.now() - startedAt;
  assert.ok(beforeMs >= 0 && beforeMs <= 3000, `${label} snapshot missed the three-second cutoff`);
  await sleep(Math.max(0, startedAt + 3850 - Date.now()));
  const after = await sample();
  const stopped = after.every((track, index) => !track.received || track.received === before[index].received);
  console.log(`R1_V1_SHARE_RECEIVER_CUTOFF ${JSON.stringify({
    label, beforeMs, afterMs: Date.now() - startedAt, stopped,
    receivedBefore: before.map(track => track.received), receivedAfter: after.map(track => track.received),
  })}`);
  assert.ok(stopped, `${label} media continued after the cutoff`);
}

async function goEgressScope({ page }) {
  const [camera, screen, audio, repairs] = await Promise.all([
    videoStats(page, 'camera'), videoStats(page, 'screen_share'), audioStats(page),
    page.evaluate(() => Object.fromEntries([...window.fixturePeers[0].currentRemoteDescription.sdp
      .matchAll(/^a=ssrc-group:FID (\d+) (\d+)\s*$/gm)].map(match => [match[1], Number(match[2])]))),
  ]);
  return {
    camera: camera.primary, screen: screen.primary, opus: audio.inboundSsrcs,
    cameraRtx: repairs[camera.primary], screenRtx: repairs[screen.primary],
  };
}

function shareReceiverStats(receivers) {
  return Promise.all(receivers.flatMap(({ page }) =>
    [videoStats(page, 'camera'), videoStats(page, 'screen_share'), audioStats(page)]));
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
      inboundSsrcs: inbound.map(row => row.ssrc),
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

async function publishFixtureOpus(publisher) {
  const result = await publisher.page.evaluate(async useSpeech => {
    const { AudioPresets, Track } = window.LivekitClient;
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
      const track = output.stream.getAudioTracks()[0];
      const publication = await window.fixtureRoom.localParticipant.publishTrack(track, {
        source: Track.Source.Microphone, red: false,
        ...(useSpeech ? { audioPreset: AudioPresets.speech } : {}),
      });
      const sender = window.fixturePeers[0].getSenders().find(candidate => candidate.track?.id === track.id);
      return { sid: publication.trackSid, maxBitrate: sender?.getParameters().encodings[0]?.maxBitrate };
    } catch (error) {
      return { failed: true, name: error.name, reason: Number(error.reason) };
    }
  }, withShareSpeechProbe);
  if (withShareSpeechProbe && !result.failed) {
    assert.equal(result.maxBitrate, 24000, 'the speech diagnostic must use the pinned SDK preset on the actual sender');
  }
  return result;
}

function subscribeFixtureOpus(subscriber, sid, value) {
  return subscriber.page.evaluate(({ sid, value }) => {
    const publication = [...window.fixtureRoom.remoteParticipants.values()]
      .find(participant => participant.trackPublications.has(sid)).trackPublications.get(sid);
    publication.setSubscribed(value);
  }, { sid, value });
}

async function verifyOpus([publisher, subscriber], engine, direction) {
  await observeOpus(subscriber);
  const published = await publishFixtureOpus(publisher);
  assert.match(published.sid ?? '', /^TR_/, `${engine} did not publish: ${JSON.stringify(published)}`);
  await subscriber.page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
    .some(participant => participant.trackPublications.has(sid)), published.sid, { timeout: 3500 });
  if (!withFullReconnect) {
    assert.equal((await audioStats(subscriber.page)).received, 0, `${engine} must honor autoSubscribe=false`);
  }

  const subscribe = value => subscribeFixtureOpus(subscriber, published.sid, value);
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
  if (!withFullReconnect) await subscribe(true);
  const first = await waitForAudio(1);
  if (withFullReconnect) {
    console.log(`R1_V1_OPUS engine=${engine} direction=${direction} firstSamples=${first} autoSubscribe=true audioTone=true`);
    return;
  }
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

async function verifyDataPolicy(peers, engine) {
  const topic = 'syncwave-fixture-data-policy';
  const lanes = ['_reliable', '_lossy'];
  const dataSnapshot = ({ page }) => page.evaluate(async () => {
    const reports = [...(await window.fixturePeers[0].getStats()).values()];
    return Object.fromEntries(reports.filter(row => row.type === 'data-channel')
      .map(({ label, state, messagesSent, messagesReceived }) => [label, { state, messagesSent, messagesReceived }]));
  });
  const identities = await Promise.all(peers.map(({ page }) => page.evaluate(topic => {
    const room = window.fixtureRoom;
    window.fixtureDeniedDataReceived = 0;
    room.on(window.LivekitClient.RoomEvent.DataReceived, (_bytes, _participant, _kind, receivedTopic) => {
      if (receivedTopic === topic) window.fixtureDeniedDataReceived++;
    });
    return { identity: room.localParticipant.identity, canPublishData: room.localParticipant.permissions?.canPublishData };
  }, topic)));
  assert.ok(identities.every(peer => peer.canPublishData === false), `${engine} must advertise disabled data publishing`);
  let before;
  for (const deadline = performance.now() + 5000; performance.now() < deadline; await sleep(75)) {
    before = await Promise.all(peers.map(dataSnapshot));
    if (before.every(state => lanes.every(lane => state[lane]?.state === 'open'))) break;
  }
  assert.ok(before?.every(state => lanes.every(lane => state[lane]?.state === 'open')),
    `${engine} must open both real SDK data channels: ${JSON.stringify(before)}`);
  const beforeAudio = await Promise.all(peers.map(({ page }) => audioStats(page)));
  for (const [index, sender] of peers.entries()) {
    const destination = identities[1 - index].identity;
    await sender.page.evaluate(async ({ topic, destination, index }) => {
      for (const reliable of [true, false]) {
        for (let sequence = 0; sequence < 5; sequence++) {
          const bytes = new TextEncoder().encode(`denied diagnostic ${index}/${reliable}/${sequence}`);
          await window.fixtureRoom.localParticipant.publishData(bytes, {
            topic, reliable, destinationIdentities: [destination],
          });
        }
      }
    }, { topic, destination, index });
  }
  await sleep(850);
  const after = await Promise.all(peers.map(dataSnapshot));
  const afterAudio = await Promise.all(peers.map(({ page }) => audioStats(page)));
  const delivered = await Promise.all(peers.map(({ page }) => page.evaluate(() => window.fixtureDeniedDataReceived)));
  const outputs = after.map((state, index) => Object.fromEntries(lanes.map(lane => [lane, {
    sent: state[lane].messagesSent - before[index][lane].messagesSent,
    received: state[lane].messagesReceived - before[index][lane].messagesReceived,
  }])));
  const audio = afterAudio.map((state, index) => state.samples - beforeAudio[index].samples);
  console.log(`R1_V1_DATA_POLICY engine=${engine} ${JSON.stringify({ outputs, delivered, audio })}`);
  assert.deepEqual(delivered, [0, 0], `${engine} delivered a denied topic`);
  assert.ok(outputs.every(peer => Object.values(peer).every(lane => lane.sent === 5 && lane.received === 0)),
    `${engine} must send all test payloads at the endpoint and deliver none: ${JSON.stringify(outputs)}`);
  assert.ok(afterAudio.every((state, index) => state.playing && audio[index] >= 4800),
    `${engine} must continue both actual Opus streams`);
}

function fixtureMicrophone({ page }) {
  return page.evaluate(() => window.fixtureRoom.localParticipant
    .getTrackPublication(window.LivekitClient.Track.Source.Microphone)?.trackSid);
}

async function verifyParticipantUpdate(commands, endpoint, publisher, survivor, initialTracks) {
  const [oldTrack, survivorTrack] = initialTracks;
  assert.ok(oldTrack && survivorTrack);
  const readGrant = async (canPublish, afterNbf = -1) => {
    for (const end = performance.now() + 4500; performance.now() < end; await sleep(40)) {
      const grant = publisher.capture.refreshes.findLast(item => item.exp > Date.now() / 1000 && item.nbf > afterNbf &&
        item.video.canPublish === canPublish && item.video.canSubscribe === canPublish);
      if (grant) return grant.token;
    }
    assert.fail('SDK did not receive refreshed current media permissions');
  };
  const observe = (peer, enabled) => peer.page.waitForFunction(({sid, enabled}) => {
    const room = window.fixtureRoom;
    const target = [room.localParticipant, ...room.remoteParticipants.values()].find(p => p.sid === sid);
    return target?.permissions?.canPublish === enabled && target.permissions.canSubscribe === enabled &&
      target.name === 'Syncwave fixture participant' && target.metadata === 'Syncwave managed participant' &&
      target.attributes['fixture-retained'] === 'true' &&
      (enabled ? !('fixture-role' in target.attributes) : target.attributes['fixture-role'] === 'restricted');
  }, {sid: publisher.sid, enabled}, {timeout: 5000});
  const restricted = await commands.next();
  assert.ok(!restricted.done);
  const { participantUpdate, updateStartedAt, priorGrant } = JSON.parse(restricted.value);
  assert.equal(participantUpdate, 'restricted');
  await Promise.all([observe(publisher, false), observe(survivor, false)]);
  assert.ok(publisher.capture.frames.includes('trackUnpublished'));
  const peerList = [publisher, survivor];
  const stopped = await Promise.all(peerList.map(({ page }) => audioStats(page)));
  const videoBefore = survivor.wire?.snapshot();
  if (withRtx) {
    assert.ok(videoBefore?.holdRepairs && videoBefore.repairs > 0,
      'the camera downlink must have real held RTX before restriction');
    assert.ok(videoBefore.lastMediaAt >= updateStartedAt - 3000,
      'camera RTP must be live when the permission change begins');
  }
  await sleep(650);
  const quiet = await Promise.all(peerList.map(({ page }) => audioStats(page)));
  for (let index = 0; index < quiet.length; index++) {
    assert.ok(quiet[index].received === 0 || quiet[index].received === stopped[index].received, 'RTP continued with revoked participant permissions');
  }
  assert.ok(grantClaims(priorGrant).exp > Date.now() / 1000);
  assert.equal(await handshakeStatus(makeJoinUrl(endpoint, '', priorGrant)), 403);
  const restrictedToken = await readGrant(false);
  const routesBefore = publisher.resumeSockets.length;
  await publisher.resumeSockets.at(-1).client.close({ code: 1012, reason: 'restricted media session resume' });
  for (const end = performance.now() + 6000; performance.now() < end; await sleep(40)) {
    if (publisher.resumeSockets.length > routesBefore && publisher.resumeSockets.at(-1).frames.includes('server:reconnect')) break;
  }
  assert.ok(publisher.resumeSockets.length > routesBefore && publisher.resumeSockets.at(-1).frames.includes('server:reconnect'));
  await observe(publisher, false);
  if (withRtx) {
    const cutoff = updateStartedAt + 3000;
    await sleep(Math.max(0, cutoff - Date.now()) + 250);
    const videoAfter = survivor.wire.snapshot();
    assert.equal(videoAfter.lastMediaAt, videoBefore.lastMediaAt);
    assert.equal(videoAfter.repairs, videoBefore.repairs);
    assert.ok(videoAfter.lastMediaAt <= cutoff);
    console.log(`R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RTX_STOPPED heldRepairs=${videoAfter.repairs} lastMediaAfterCommandMs=${videoAfter.lastMediaAt - updateStartedAt}`);
  }
  console.log('R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RESTRICTED sameSid=true oldGrantDenied=true bidirectionalRtpStopped=true restrictedRefresh=true');

  const restored = await commands.next();
  assert.ok(!restored.done && JSON.parse(restored.value).participantUpdate === 'restored');
  await Promise.all([observe(publisher, true), observe(survivor, true)]);
  assert.ok(grantClaims(restrictedToken).exp > Date.now() / 1000);
  assert.equal(await handshakeStatus(makeJoinUrl(endpoint, '', restrictedToken)), 403);
  await readGrant(true, grantClaims(restrictedToken).nbf);
  const before = await Promise.all(peerList.map(({ page }) => audioStats(page)));
  const publication = await publishFixtureOpus(publisher);
  assert.match(publication.sid ?? '', /^TR_/, JSON.stringify(publication));
  assert.notEqual(publication.sid, oldTrack);
  await survivor.page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
    .some(peer => peer.trackPublications.has(sid)), publication.sid, { timeout: 3500 }).catch(async (error) => {
    const [upstream, downstream] = await Promise.all(peerList.map(({ page }) => page.evaluate(async () => {
      const [transport] = window.fixturePeers;
      const stats = [...(await transport.getStats()).values()];
      const selectedPair = stats.find(entry => entry.type === 'transport')?.selectedCandidatePairId;
      const pair = stats.find(entry => entry.id === selectedPair);
      return {
        state: window.fixtureRoom.state,
        signaling: transport.signalingState,
        ice: transport.iceConnectionState,
        localPort: stats.find(entry => entry.id === pair?.localCandidateId)?.port,
        remotePort: stats.find(entry => entry.id === pair?.remoteCandidateId)?.port,
        senders: transport.getTransceivers().map(({ mid, direction, currentDirection, sender }) => ({
          mid, direction, currentDirection, kind: sender.track?.kind, ready: sender.track?.readyState,
        })),
        packets: stats.filter(entry => entry.type === 'outbound-rtp')
          .map(({ mid, kind, packetsSent }) => ({ mid, kind, packetsSent })),
        sdpErrors: window.fixtureSdp,
      };
    })));
    console.log(`R1_V1_PARTICIPANT_REPUBLISH_TIMEOUT ${JSON.stringify({
      upstream, downstream, wire: peerList.map(peer => peer.wire?.snapshot()),
      signals: peerList.map(peer => peer.resumeSockets.at(-1)?.frames),
    })}`);
    throw error;
  });
  await subscribeFixtureOpus(survivor, publication.sid, true);
  await subscribeFixtureOpus(publisher, survivorTrack, true);
  let after;
  for (const end = performance.now() + 4500; performance.now() < end; await sleep(75)) {
    after = await Promise.all(peerList.map(({ page }) => audioStats(page)));
    if (after.every((state, i) => state.playing && state.toneDb > -65 && state.samples - before[i].samples >= 24000)) break;
  }
  assert.ok(after?.every((state, i) => state.playing && state.toneDb > -65 && state.samples - before[i].samples >= 24000));
  console.log('R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RESTORED sameSid=true newPublisherTrack=true bidirectionalOpus=true attributeDeleted=true');
  return publisher.resumeSockets.at(-1);
}

async function verifyRoomServiceMute(publisher, subscriber) {
  const microphone = await publisher.page.evaluate(() => window.fixtureRoom.localParticipant
    .getTrackPublication(window.LivekitClient.Track.Source.Microphone)?.trackSid);
  assert.ok(microphone);
  await Promise.all([
    publisher.page.waitForFunction(sid => window.fixtureRoom.localParticipant.trackPublications.get(sid)?.isMuted,
      microphone, { timeout: 2500 }),
    subscriber.page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
      .some(peer => peer.trackPublications.get(sid)?.isMuted), microphone, { timeout: 2500 }),
  ]);
  await sleep(250);
  const muted = await audioStats(subscriber.page);
  assert.ok(muted.received > 0);
  await sleep(430);
  const quiet = await audioStats(subscriber.page);
  assert.equal(quiet.received, muted.received, 'the muted track must stop sending actual RTP');
  const started = Date.now();
  await publisher.page.evaluate(sid => window.fixtureRoom.localParticipant.trackPublications.get(sid).unmute(), microphone);
  let after;
  while (Date.now() - started < 4000) {
    after = await audioStats(subscriber.page);
    if (after.received > quiet.received && after.samples - quiet.samples >= 12000 && after.toneDb > -65) break;
    await sleep(75);
  }
  assert.ok(after?.received > quiet.received && after.samples - quiet.samples >= 12000 && after.toneDb > -65);
  assert.deepEqual(after.inboundIds, muted.inboundIds);
  console.log(`R1_V1_ROOM_SERVICE_MUTE sameInbound=true silentPackets=0 resumedSamples=${after.samples - quiet.samples} resumedMs=${Date.now() - started}`);
}

async function verifyRoomServiceSubscriptions(commands, publisher, subscriber, original) {
  const read = async expected => {
    const command = await commands.next();
    assert.ok(!command.done);
    assert.equal(JSON.parse(command.value).subscriptions, expected);
  };
  await read(false);
  await sleep(350);
  const [quiet, beforeReverse] = await Promise.all([audioStats(subscriber.page), audioStats(publisher.page)]);
  await sleep(450);
  const [quietAfter, reverse] = await Promise.all([audioStats(subscriber.page), audioStats(publisher.page)]);
  assert.equal(quietAfter.received, quiet.received, 'the unsubscribed direction must stop receiving RTP');
  assert.ok(reverse.samples - beforeReverse.samples >= 12000);
  console.log(`R1_V1_ROOM_SERVICE_SUBSCRIPTIONS_OFF forwardPackets=0 reverseSamples=${reverse.samples - beforeReverse.samples}`);

  await read(true);
  const started = Date.now();
  let current;
  while (Date.now() - started < 5000) {
    current = await audioStats(subscriber.page);
    if (current.playing && current.toneDb > -65 && current.samples >= 12000 &&
      current.inboundIds.some(id => !original.inboundIds.includes(id))) break;
    await sleep(75);
  }
  assert.ok(current.playing && current.toneDb > -65 && current.samples >= 12000 &&
    current.inboundIds.some(id => !original.inboundIds.includes(id)));
  console.log(`R1_V1_ROOM_SERVICE_SUBSCRIPTIONS_ON decodedSamples=${current.samples} renegotiated=true resumedMs=${Date.now() - started}`);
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

async function verifyFullReconnect([publisher, subscriber], engine, commands) {
  const peers = [publisher, subscriber];
  const oldPicture = await videoStats(subscriber.page);
  assert.ok(oldPicture.width > 0 && oldPicture.height > 0 && oldPicture.presented >= 6);
  const before = await Promise.all(peers.map(peer => peer.page.evaluate(() => ({
    identity: window.fixtureRoom.localParticipant.identity,
    sid: window.fixtureRoom.localParticipant.sid,
    connectionIndex: window.fixturePeers.length - 1,
    audioAttachments: window.fixtureOpus.attached,
    videoAttachments: window.fixtureVideo?.attachment ?? 0,
  }))));
  const offsets = peers.map(peer => peer.resumeSockets.length);
  const gates = peers.map(peer => peer.holdNextSignal());
  const requestedAt = Date.now();
  try {
    console.log(`R1_V1_JOIN_RESTART_REQUEST engine=${engine}`);
    const reply = await commands.next();
    assert.ok(!reply.done);
    assert.equal(JSON.parse(reply.value).mediaRestarted, engine);
  } finally {
    for (const gate of gates) gate.release();
  }

  const active = await Promise.all(peers.map(async (peer, index) => {
    const previous = before[index];
    await peer.page.waitForFunction(({ sid, connectionIndex }) => {
      const room = window.fixtureRoom;
      const fresh = window.fixturePeers.at(-1);
      return room.state === 'connected' && room.localParticipant.sid !== sid &&
        window.fixturePeers.length > connectionIndex + 1 &&
        window.fixturePeers[connectionIndex].connectionState === 'closed' && fresh.connectionState === 'connected';
    }, previous, { timeout: 9000 });
    const identity = await peer.page.evaluate(() => {
      // Point the fixture's stats helpers at the new connection after checking the old one closed.
      window.fixturePeers = [window.fixturePeers.at(-1)];
      const local = window.fixtureRoom.localParticipant;
      return { sid: local.sid, identity: local.identity };
    });
    assert.equal(identity.identity, previous.identity);
    assert.match(identity.sid, /^PA_/);
    assert.notEqual(identity.sid, previous.sid);
    const routes = peer.resumeSockets.slice(offsets[index]);
    const stale = routes.findIndex(route => route.leave?.reason === DisconnectReason.STATE_MISMATCH &&
      route.leave?.action === LeaveRequest_Action.RECONNECT);
    const fresh = routes.findIndex(route => route.frames[0] === 'server:join');
    assert.ok(stale >= 0 && fresh > stale, `${engine} must return a stale Leave before the fresh Join`);
    peer.sid = identity.sid;
    return identity.sid;
  }));
  assert.notEqual(active[0], active[1]);

  const snapshots = await Promise.all([audioStats(publisher.page), audioStats(subscriber.page), videoStats(subscriber.page)]);
  let decoded;
  for (const deadline = requestedAt + 12000; Date.now() < deadline;) {
    const [left, right, video, attachments] = await Promise.all([
      audioStats(publisher.page), audioStats(subscriber.page), videoStats(subscriber.page),
      Promise.all(peers.map(peer => peer.page.evaluate(() => ({
        audio: window.fixtureOpus.attached,
        video: window.fixtureVideo?.attachment ?? 0,
        remote: [...window.fixtureRoom.remoteParticipants.values()].map(participant => ({ sid: participant.sid, identity: participant.identity })),
      })))),
    ]);
    const audio = [left, right];
    const audioSamples = audio.map((stats, index) => stats.samples - snapshots[index].samples);
    const frames = video.presented - snapshots[2].presented;
    const newAttachments = attachments.every((entry, index) => entry.audio > before[index].audioAttachments) &&
      attachments[1].video > before[1].videoAttachments;
    const newRoster = attachments.every(({ remote }, index) => remote.length === 1 &&
      remote[0].sid === active[1 - index] && remote[0].identity === before[1 - index].identity);
    const visible = video.mime === 'video/vp8' && video.keyframes > 0 && video.width === oldPicture.width &&
      video.height === oldPicture.height;
    if (newAttachments && newRoster && visible && frames >= 6 && audioSamples.every(count => count >= 12000) &&
        audio.every(stats => stats.opus && stats.playing && stats.toneDb > -65)) {
      decoded = { frames, audioSamples, elapsedMs: Date.now() - requestedAt };
      break;
    }
    await sleep(65);
  }
  assert.ok(decoded, `${engine} must decode both directions of Opus and fresh VP8 within 12 seconds`);
  console.log(`R1_V1_JOIN_RESTARTED engine=${engine} ${JSON.stringify({ peers: 2, oldConnectionsClosed: true,
    identitiesKept: true, freshRoster: true, staleLeaveBeforeFreshJoin: true, ...decoded })}`);
}

async function verifyIceRestart([publisher, subscriber], engine) {
  const trackIds = () => subscriber.page.evaluate(sid => {
    const peer = [...window.fixtureRoom.remoteParticipants.values()].find(peer => peer.sid === sid);
    return [...(peer?.trackPublications.values() ?? [])].map(track => track.trackSid).sort();
  }, publisher.sid);
  const [videoBefore, callerAudio, peerAudio, tracks] = await Promise.all([
    videoStats(subscriber.page), audioStats(publisher.page), audioStats(subscriber.page), trackIds(),
  ]);
  assert.ok(videoBefore.primary > 0 && videoBefore.frames >= 6 && tracks.length >= 2);
  const signal = publisher.resumeSockets.at(-1);
  const offset = signal.frames.length;
  const start = performance.now();
  const connectivity = await publisher.page.evaluate(async () => {
    const room = window.fixtureRoom;
    const manager = room.engine.pcManager;
    const peer = window.fixturePeers[0];
    const credential = (description, field) => new RegExp(`^a=ice-${field}:(\\S+)`, 'm').exec(description?.sdp ?? '')?.[1];
    const localBefore = peer.currentLocalDescription;
    const remoteBefore = peer.currentRemoteDescription;
    if (!localBefore || !remoteBefore || peer.signalingState !== 'stable') throw Error('ICE restart needs a settled connection');
    const before = await manager.getIceSessions();
    const result = manager.waitForIceRestart(before, 6500);
    await manager.triggerIceRestart();
    const signal = (await result).publisher;
    const after = await manager.getIceSessions();
    const changed = (beforeDescription, afterDescription, field) => {
      const oldValue = credential(beforeDescription, field);
      const newValue = credential(afterDescription, field);
      return Boolean(oldValue && newValue && oldValue !== newValue);
    };
    return {
      signal, roomState: room.state, sid: room.localParticipant.sid, peers: window.fixturePeers.length,
      samePeer: peer === window.fixturePeers[0],
      pairOnNewCredentials: Boolean(before.publisher.localUfrag && after.publisher.localUfrag &&
        after.publisher.localUfrag !== before.publisher.localUfrag && after.publisher.localUfrag === after.publisher.pairUfrag),
      localPasswordChanged: changed(localBefore, peer.currentLocalDescription, 'pwd'),
      answerUfragChanged: changed(remoteBefore, peer.currentRemoteDescription, 'ufrag'),
    };
  });
  const [videoAfterIce, callerAfterIce, peerAfterIce] = await Promise.all([
    videoStats(subscriber.page), audioStats(publisher.page), audioStats(subscriber.page),
  ]);
  const sameIds = (a, b) => a.inboundIds.join(',') === b.inboundIds.join(',');
  let result;
  for (const deadline = start + 12000; performance.now() < deadline; await sleep(60)) {
    const [video, a, b, currentTracks] = await Promise.all([
      videoStats(subscriber.page), audioStats(publisher.page), audioStats(subscriber.page), trackIds(),
    ]);
    result = {
      sameVideo: video.primary === videoBefore.primary && video.primary === videoAfterIce.primary,
      newFrames: video.presented - videoAfterIce.presented,
      sameTracks: currentTracks.join(',') === tracks.join(','),
      stableAudio: sameIds(a, callerAudio) && sameIds(a, callerAfterIce) && sameIds(b, peerAudio) && sameIds(b, peerAfterIce),
      newAudioSamples: [a.samples - callerAfterIce.samples, b.samples - peerAfterIce.samples],
      tonesPreserved: a.playing && b.playing && a.toneDb > -65 && b.toneDb > -65,
    };
    if (result.sameVideo && result.sameTracks && result.newFrames >= 6 && result.stableAudio && result.tonesPreserved &&
        result.newAudioSamples.every(count => count >= 12000)) break;
  }
  const messages = signal.frames.slice(offset).filter(frame => frame === 'client:offer' || frame === 'server:answer');
  const evidence = { ...connectivity, ...result, messages, elapsedMs: Math.ceil(performance.now() - start), countedAfterNewPair: true };
  const valid = connectivity.signal !== 'timeout' && connectivity.pairOnNewCredentials && connectivity.localPasswordChanged &&
    connectivity.roomState === 'connected' && connectivity.samePeer && connectivity.peers === 1 && connectivity.sid === publisher.sid &&
    messages[0] === 'client:offer' && messages.includes('server:answer') && result?.sameVideo && result.sameTracks &&
    result.newFrames >= 6 && result.stableAudio && result.tonesPreserved && result.newAudioSamples.every(count => count >= 12000) &&
    evidence.elapsedMs <= 12000;
  console.log(`R1_V1_ICE_RESTART engine=${engine} ${JSON.stringify({ ...evidence, valid })}`);
  assert.ok(valid, `${engine} must use the new selected ICE generation and retain the existing decoded media`);
}

async function verifyRoomServiceMetadata(commands, peers) {
  const [publisher, subscriber] = peers;
  const before = await Promise.all(peers.map(({ page }) => audioStats(page)));
  const observeMetadata = ({ page }, sequence) => page.waitForFunction(expected =>
    JSON.stringify(window.fixtureMetadataEvents) === JSON.stringify(expected) &&
    (window.fixtureRoom.metadata ?? '') === expected.at(-1), sequence, { timeout: 5000 });
  const roomFrames = peer => peer.capture.frames.filter(frame => frame === 'roomUpdate').length;
  const oldPublisher = publisher.resumeSockets.at(-1);
  const initial = await commands.next();
  assert.ok(!initial.done);
  const { metadata } = JSON.parse(initial.value);
  assert.ok(metadata);
  await Promise.all(peers.map(peer => observeMetadata(peer, [metadata])));
  assert.deepEqual(peers.map(roomFrames), [1, 1]);

  const gate = publisher.holdNextSignal();
  try {
    await Promise.all([
      oldPublisher.client.close({ code: 1012, reason: 'isolated metadata resume fixture' }),
      oldPublisher.server.close({ code: 1012, reason: 'isolated metadata resume fixture' }),
    ]);
    const timer = new AbortController();
    try {
      await Promise.race([gate.entered,
        sleep(5000, undefined, { signal: timer.signal }).then(() => assert.fail('SDK did not attempt WSS resume'))]);
    } finally {
      timer.abort();
    }
    console.log('R1_V1_ROOM_SERVICE_METADATA_DETACHED currentClientsUpdated=2 resumeHeld=true');
    const cleared = await commands.next();
    assert.ok(!cleared.done && JSON.parse(cleared.value).metadata === '');
    await observeMetadata(subscriber, [metadata, '']);
    assert.equal(roomFrames(publisher), 1);
    assert.equal(roomFrames(subscriber), 2);
  } finally {
    gate.release();
  }
  await observeMetadata(publisher, [metadata, '']);
  await publisher.page.waitForFunction(sid => window.fixtureRoom.state === 'connected' &&
    window.fixtureRoom.localParticipant.sid === sid, publisher.sid, { timeout: 5000 });
  const resumed = publisher.resumeSockets.at(-1);
  assert.notEqual(resumed, oldPublisher);
  const resumeAt = resumed.frames.indexOf('server:reconnect');
  const roomAt = resumed.frames.indexOf('server:roomUpdate');
  assert.ok(resumeAt >= 0 && roomAt > resumeAt);
  await Promise.all(peers.map(async ({ page }, index) => {
    const current = await audioStats(page);
    assert.deepEqual(current.inboundIds, before[index].inboundIds);
    assert.ok(current.playing && current.samples > before[index].samples);
  }));
  assert.deepEqual(peers.map(roomFrames), [2, 2]);
  console.log('R1_V1_ROOM_SERVICE_METADATA_RESUMED currentMetadataClear=true sameSid=true sameAudio=true roomUpdatesPerClient=2');
  return resumed;
}

async function verifyRoomServiceRemove(commands, browser, endpoint, publisher, subscriber, originalToken) {
  const removal = await commands.next();
  assert.ok(!removal.done);
  const { removedAt, removedToken } = JSON.parse(removal.value);
  const closeMs = await observedClose(publisher.capture, removedAt, 'private media removal');
  assert.ok(publisher.capture.leaveReasons.includes(DisconnectReason.PARTICIPANT_REMOVED));
  const refresh = publisher.capture.refreshes.findLast(candidate => candidate.exp > Date.now() / 1000);
  assert.ok(refresh, 'remove must exercise an actual still-valid SDK refresh');
  for (const token of [originalToken, refresh.token, removedToken]) {
    assert.ok(grantClaims(token).exp > Date.now() / 1000);
    assert.equal(await handshakeStatus(makeJoinUrl(endpoint, '', token)), 403);
    assert.equal(await handshakeStatus(makeJoinUrl(endpoint, publisher.sid, token)), 403);
  }
  const validation = makeJoinUrl(endpoint, '', removedToken);
  validation.pathname = '/rtc/v1/validate';
  assert.equal(await handshakeStatus(validation, false), 403);
  await subscriber.page.waitForFunction(() => window.fixtureRoom.remoteParticipants.size === 0,
    undefined, { timeout: 3000 });
  const before = await audioStats(subscriber.page);
  await sleep(650);
  const after = await audioStats(subscriber.page);
  assert.ok(after.received === 0 || after.received === before.received, 'removed publisher RTP must stop');
  console.log(`R1_V1_ROOM_SERVICE_REMOVE_EVICTED closeAfterMs=${closeMs} joinAndResumeDenied=6 validationDenied=true originalAndSdkRefresh=true stoppedRtp=true`);
  const fresh = await commands.next();
  assert.ok(!fresh.done);
  const { rejoinToken } = JSON.parse(fresh.value);
  const replacement = await browserJoin(browser, endpoint, rejoinToken, grantClaims(rejoinToken), 'replacement');
  assert.notEqual(replacement.sid, publisher.sid);
  await verifyOpus([replacement, subscriber], 'rust', 'replacement-to-survivor');
  console.log('R1_V1_ROOM_SERVICE_REMOVE_REJOINED freshAuthority=true newSid=true actualOpus=true');
  return replacement;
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
  return page.evaluate(async observeAudio => {
    const peer = window.fixturePeers[0];
    const sampleStartedAt = Date.now();
    const reports = await peer.getStats();
    const stats = [...reports.values()];
    const capture = window.fixtureShareCapture;
    const sourcesByTrack = new Map(Object.entries(capture ?? {}).map(([source, state]) => [state.trackId, source]));
    const describeEncodings = sender => sender.getParameters().encodings?.map(({
      rid, active, maxBitrate, maxFramerate, scaleResolutionDownBy, scalabilityMode,
    }) => ({ rid, active, maxBitrate, maxFramerate, scaleResolutionDownBy, scalabilityMode }));
    const senders = peer.getSenders().filter(sender => sender.track?.kind === 'video').map(sender => ({
      source: sourcesByTrack.get(sender.track.id), trackId: sender.track.id,
      trackFrameRate: sender.track.getSettings().frameRate, contentHint: sender.track.contentHint,
      encodings: describeEncodings(sender),
    }));
    const videoSources = stats.filter(row => row.type === 'media-source' && row.kind === 'video').map(row => ({
      id: row.id, source: sourcesByTrack.get(row.trackIdentifier), trackId: row.trackIdentifier,
      width: row.width, height: row.height, frames: row.frames, framesPerSecond: row.framesPerSecond,
      timestamp: row.timestamp,
    }));
    const audio = observeAudio && stats.find(row => row.type === 'outbound-rtp' && row.kind === 'audio');
    return {
      encodings: senders[0]?.encodings,
      capture,
      senders,
      videoSources,
      sampleStartedAt,
      sampleEndedAt: Date.now(),
      audio: audio ? { ssrc: audio.ssrc, packets: audio.packetsSent, timestamp: audio.timestamp,
        packetTimeMs: Number(/^a=ptime:(\d+)\r?$/m.exec(peer.currentRemoteDescription.sdp)?.[1] ?? 0) } : undefined,
      layers: stats.filter(row => row.type === 'outbound-rtp' && row.kind === 'video').map(row => {
        const pair = reports.get(reports.get(row.transportId)?.selectedCandidatePairId);
        return {
          ssrc: row.ssrc, rid: row.rid, width: row.frameWidth, height: row.frameHeight, frames: row.framesEncoded,
          packets: row.packetsSent, bytes: row.bytesSent, limit: row.qualityLimitationReason,
          scalabilityMode: row.scalabilityMode, pli: row.pliCount, timestamp: row.timestamp, framesSent: row.framesSent,
          keyframes: row.keyFramesEncoded, encodeSeconds: row.totalEncodeTime, encoder: row.encoderImplementation,
          limitSeconds: row.qualityLimitationDurations, mediaSourceId: row.mediaSourceId,
          targetBitrate: row.targetBitrate, framesPerSecond: row.framesPerSecond,
          availableOutgoingBitrate: pair?.availableOutgoingBitrate, pairRtt: pair?.currentRoundTripTime,
        };
      }),
    };
  }, withShareOpus40ms);
}

function verifyOpusPacketTime(engine, phase, before, after) {
  if (!withShareOpus40ms) return;
  assert.ok(before.audio?.ssrc > 0 && after.audio?.ssrc === before.audio.ssrc);
  assert.equal(before.audio.packetTimeMs, 40);
  assert.equal(after.audio.packetTimeMs, 40);
  const elapsedMs = after.audio.timestamp - before.audio.timestamp;
  const packets = after.audio.packets - before.audio.packets;
  const packetsPerSecond = packets * 1000 / elapsedMs;
  console.log(`R1_V1_SHARE_OPUS_PACKET_TIME engine=${engine} ${JSON.stringify({ phase, elapsedMs, packets, packetsPerSecond })}`);
  assert.ok(packetsPerSecond >= 20 && packetsPerSecond <= 30, 'the live sender must actually use 40 ms Opus packets');
}

function shareFrameCosts(publisher, subscriber, upstream, tracks, start, end) {
  if (!withSharePriority || !subscriber.feedback) return;
  return {
    windowMs: end - start,
    uplink: publisher.feedback ? upstream.layers.map(({ ssrc, rid, width, height }) => ({
      rid, width, height, ssrc, stages: publisher.feedback.frameCosts(ssrc, start, end, 12),
    })) : [],
    downlink: Object.fromEntries(Object.entries(tracks).map(([source, stats]) =>
      [source, subscriber.feedback.frameCosts(stats.primary, start, end, 12)])),
  };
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

async function stopCoexistCapture(page) {
  if (!withShareCoexist || page.isClosed()) return;
  await page.evaluate(() => window.fixtureShareCaptureStops?.forEach(stop => stop()));
}

function healthyShareHigh(state, initial = state) {
  return state?.camera.lastFrame?.width === 640 && state.camera.lastFrame.height === 360 &&
    state.screen_share.lastFrame?.width === 1280 && state.screen_share.lastFrame.height === 720 &&
    state.camera.primary > 0 && state.screen_share.primary > 0 && state.camera.primary !== state.screen_share.primary &&
    state.camera.primary === initial.camera.primary && state.screen_share.primary === initial.screen_share.primary &&
    state.screen_share.screenBandContrast >= 100 && state.audio.playing && state.audio.inboundIds.length > 0 &&
    state.audio.inboundIds.join(',') === initial.audio.inboundIds.join(',');
}

function healthyShareWindow(before, after, initial, stable) {
  const cameraFrames = after.camera.presented - before.camera.presented;
  const shareFrames = after.screen_share.presented - before.screen_share.presented;
  const audioSamples = after.audio.samples - before.audio.samples;
  return {
    cameraFrames, shareFrames, audioSamples, stable,
    decoded: [after.camera.frames - before.camera.frames, after.screen_share.frames - before.screen_share.frames],
    widths: [after.camera.lastFrame?.width, after.screen_share.lastFrame?.width],
    ssrcs: [after.camera.primary, after.screen_share.primary],
    passed: stable && healthyShareHigh(before, initial) && healthyShareHigh(after, initial) &&
      cameraFrames >= 12 && shareFrames >= 12 && audioSamples >= 24000 && after.audio.toneDb > -65,
  };
}

async function verifyShareCoexist([publisher, subscriber, observer], engine) {
  const sources = [{ source: 'camera', width: 640, height: 360, rate: 180000 },
    { source: 'screen_share', width: 1280, height: 720, rate: 320000 }];
  const receivers = observer ? [subscriber, observer] : [subscriber];
  for (const { source } of sources) {
    await Promise.all(receivers.map(peer => observeVideo(peer, source)));
  }
  if (observer) {
    const microphone = await fixtureMicrophone(publisher);
    assert.ok(microphone, 'the healthy observer needs the real publisher microphone');
    await observeOpus(observer);
    await observer.page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
      .some(peer => peer.trackPublications.has(sid)), microphone, { timeout: 5000 });
    await subscribeFixtureOpus(observer, microphone, true);
  }
  for (const format of sources) {
    const sid = await publisher.page.evaluate(async ({ source, width, height, rate, priority, motionProbe, scalabilityProbe, cameraLowProbeKbps, cameraLowProbeFps }) => {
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
      const track = canvas.captureStream(0).getVideoTracks()[0];
      const contentHintBefore = track.contentHint;
      if (share && motionProbe) track.contentHint = 'motion';
      const framePeriodMs = 1000 / 12;
      const capture = { trackId: track.id, contentHintBefore, requested: 0, cadenceSkips: 0,
        startedAt: performance.now(), observedAt: null };
      (window.fixtureShareCapture ??= {})[source] = capture;
      let nextFrameAt = capture.startedAt;
      let timer;
      const captureFrame = () => {
        if (track.readyState === 'ended') return;
        track.requestFrame();
        draw();
        capture.requested++;
        capture.observedAt = performance.now();
        nextFrameAt += framePeriodMs;
        if (nextFrameAt <= capture.observedAt) {
          capture.cadenceSkips += Math.floor((capture.observedAt - nextFrameAt) / framePeriodMs) + 1;
          nextFrameAt = capture.observedAt + framePeriodMs;
        }
        timer = setTimeout(captureFrame, Math.ceil(nextFrameAt - capture.observedAt));
      };
      captureFrame();
      track.addEventListener('ended', () => clearTimeout(timer), { once: true });
      (window.fixtureShareCaptureStops ??= []).push(() => {
        clearTimeout(timer);
        track.stop();
      });
      const encoding = { maxBitrate: priority ? (share ? 155000 : 215000) : rate, maxFramerate: 12 };
      const lowBps = share ? 65000 : (cameraLowProbeKbps || 45) * 1000;
      const lowFps = share ? 12 : cameraLowProbeFps;
      const lowLayer = priority && [new window.LivekitClient.VideoPreset(width / 2, height / 2, lowBps, lowFps)];
      const publication = await window.fixtureRoom.localParticipant.publishTrack(track, {
        source, videoCodec: 'vp8', backupCodec: false, simulcast: priority,
        videoEncoding: encoding, screenShareEncoding: encoding, degradationPreference: 'maintain-resolution',
        ...(priority ? { videoSimulcastLayers: lowLayer, screenShareSimulcastLayers: lowLayer } : {}),
      });
      if (share && scalabilityProbe) {
        const sender = window.fixturePeers[0].getSenders().find(candidate => candidate.track?.id === track.id);
        if (!sender) throw new Error('No actual RTCRtpSender for the published screen');
        const params = sender.getParameters();
        const encoding = params.encodings.find(encoding => encoding.rid === 'h');
        if (!encoding) throw new Error('No active high sharing RID for the scalability probe');
        encoding.scalabilityMode = scalabilityProbe;
        await sender.setParameters(params);
        if (sender.getParameters().encodings.find(encoding => encoding.rid === 'h')?.scalabilityMode !== scalabilityProbe) {
          throw new Error('The actual High RID did not adopt the requested scalability mode');
        }
      }
      return publication.trackSid;
    }, { ...format, priority: withSharePriority, motionProbe: withShareMotionProbe, scalabilityProbe: shareScalabilityProbe,
      cameraLowProbeKbps, cameraLowProbeFps });
    await Promise.all(receivers.map(async ({ page }) => {
      await page.waitForFunction(sid => [...window.fixtureRoom.remoteParticipants.values()]
        .some(peer => peer.trackPublications.has(sid)), sid, { timeout: 5000 });
      await page.evaluate(sid => {
        const peer = [...window.fixtureRoom.remoteParticipants.values()].find(peer => peer.trackPublications.has(sid));
        peer.trackPublications.get(sid).setSubscribed(true);
      }, sid);
    }));
  }
  const sampleReceiver = async ({ page }) => Object.fromEntries(await Promise.all([
    ...sources.map(async ({ source }) => [source, await videoStats(page, source)]),
    audioStats(page).then(audio => ['audio', audio]),
  ]));
  const sample = async () => {
    const [limited, healthy] = await Promise.all(receivers.map(sampleReceiver));
    return observer ? { ...limited, healthy } : limited;
  };
  let before;
  const startupAt = performance.now();
  for (const deadline = startupAt + 10000; performance.now() < deadline; await sleep(75)) {
    before = await sample();
    if ((!observer || healthyShareHigh(before.healthy)) &&
      sources.every(({ source, width, height }) => before[source].lastFrame?.width === width &&
      before[source].lastFrame?.height === height && before[source].presented >= 6)) break;
  }
  const startupMs = Math.ceil(performance.now() - startupAt);
  const linkBefore = subscriber.weakLink?.snapshot();
  const windowAt = performance.now();
  const windowStartedAt = Date.now();
  const publisherStart = publisherLayers(publisher.page).then(value => ({ value }), error => ({ error }));
  let healthyStayedHigh = true;
  if (observer) {
    while (performance.now() - windowAt < 3000) {
      const current = await sample();
      healthyStayedHigh &&= healthyShareHigh(current.healthy, before.healthy);
      await sleep(90);
    }
  } else {
    await sleep(3000);
  }
  const after = await sample();
  const windowEndedAt = Date.now();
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
  const [publisherStartSample, upstream] = await Promise.all([publisherStart, publisherLayers(publisher.page)]);
  if (publisherStartSample.error) throw publisherStartSample.error;
  const upstreamAtWindowStart = publisherStartSample.value;
  verifyOpusPacketTime(engine, 'initial', upstreamAtWindowStart, upstream);
  if (cameraLowProbeKbps) {
    const camera = upstream.senders.find(sender => sender.source === 'camera');
    const encoding = camera?.encodings.find(encoding => encoding.rid === 'q');
    assert.equal(encoding?.maxBitrate, cameraLowProbeKbps * 1000, 'the actual 180p sender must read back the requested ceiling');
    assert.equal(encoding.scaleResolutionDownBy, 2);
    assert.equal(encoding.maxFramerate, cameraLowProbeFps);
    console.log(`R1_V1_CAMERA_LOW_DIAGNOSTIC engine=${engine} ${JSON.stringify({ encoding })}`);
  }
  if (withShareMotionProbe) {
    const sender = upstream.senders.find(sender => sender.source === 'screen_share');
    assert.equal(sender?.contentHint, 'motion', 'Chromium must report the motion hint on the actual sharing sender');
    console.log(`R1_V1_SHARE_MOTION_DIAGNOSTIC engine=${engine} ${JSON.stringify({
      before: upstream.capture.screen_share.contentHintBefore, after: sender.contentHint, encodings: sender.encodings,
    })}`);
  }
  if (shareScalabilityProbe) {
    const sender = upstream.senders.find(sender => sender.source === 'screen_share');
    const source = upstream.videoSources.find(source => source.source === 'screen_share');
    const layer = upstream.layers.find(layer => layer.mediaSourceId === source?.id && layer.rid === 'h');
    const actual = sender?.encodings.find(encoding => encoding.rid === 'h');
    console.log(`R1_V1_SHARE_SCALABILITY_DIAGNOSTIC engine=${engine} ${JSON.stringify({
      requested: shareScalabilityProbe, actual, observedMode: layer?.scalabilityMode, encodedFrames: layer?.frames,
    })}`);
    assert.equal(actual?.scalabilityMode, shareScalabilityProbe);
    assert.equal(layer?.scalabilityMode, shareScalabilityProbe);
  }
  const healthy = observer ? healthyShareWindow(before.healthy, after.healthy, before.healthy, healthyStayedHigh) : undefined;
  const passed = (!healthy || healthy.passed) &&
    video.every(track => track.passed && track.ssrc > 0) && video[0].ssrc !== video[1].ssrc &&
    contrast >= 100 && audioSamples >= 24000 && after.audio.playing && after.audio.toneDb > -65 &&
    after.audio.inboundIds.join(',') === before.audio.inboundIds.join(',') &&
    (!linkBefore || withSharePriority || linkAfter.download.randomDrops > linkBefore.download.randomDrops);
  const wireFrames = shareFrameCosts(publisher, subscriber, upstream, {
    camera: after.camera, screen_share: after.screen_share,
  }, windowStartedAt, windowEndedAt);
  console.log(`R1_V1_SHARE_COEXIST engine=${engine} ${JSON.stringify({ startupMs, windowMs, video,
    audioSamples, contrast, linkBefore, linkAfter, upstreamAtWindowStart, upstream, wireFrames, before, after, healthy, passed })}`);
  if (observer) {
    const observerPath = await assertTurnPath(observer.page, observer.turnUrl);
    assert.ok(subscriber.weakLink && !observer.weakLink && !publisher.weakLink);
    const visibility = await Promise.all(receivers.map(({ page }) => page.evaluate(() => document.visibilityState)));
    console.log(`R1_V1_ADAPTIVE_CONNECTED engine=${engine} dualHigh=${passed} observerPath=${JSON.stringify(observerPath)} visibility=${visibility.join(',')}`);
  }
  if (goPartitionFirst) return passed;
  if (shareEncoderProbeBps) {
    const encoder = await shareEncoderCeiling(publisher, shareEncoderProbeBps);
    try {
      await observeShareEncoder(publisher, subscriber, engine, sample, encoder);
      if (passed) return await verifySharePriority({ publisher, subscriber, engine, sample, initial: after, encoder });
      return false;
    } finally {
      await shareEncoderCeiling(publisher, encoder.before);
    }
  }
  return withSharePriority && passed
    ? verifySharePriority({ publisher, subscriber, engine, sample, initial: after })
    : passed;
}

async function shareEncoderCeiling(publisher, maxBitrate = null) {
  const settings = await publisher.page.evaluate(async maxBitrate => {
    const { Track } = window.LivekitClient;
    const track = window.fixtureRoom.localParticipant.getTrackPublication(Track.Source.ScreenShare)?.track;
    const sender = window.fixturePeers[0].getSenders().find(sender => sender.track && sender.track.id === track?.mediaStreamTrack?.id);
    const parameters = sender?.getParameters();
    const high = parameters?.encodings.find(encoding => encoding.rid === 'h');
    if (!high || !Number.isInteger(high.maxBitrate)) throw Error('The active 720p screen sender has no writable bitrate ceiling');
    const before = high.maxBitrate;
    if (maxBitrate === null || before === maxBitrate) return { rid: high.rid, before, after: before };
    high.maxBitrate = maxBitrate;
    await sender.setParameters(parameters);
    const after = sender.getParameters().encodings.find(encoding => encoding.rid === 'h')?.maxBitrate;
    return { rid: high.rid, before, after };
  }, maxBitrate);
  if (maxBitrate !== null) assert.equal(settings.after, maxBitrate);
  return settings;
}

async function observeShareEncoder(publisher, subscriber, engine, sample, encoder) {
  await sleep(1500);
  const before = await sample();
  const start = Date.now();
  let stable = before.screen_share.lastFrame?.width === 1280 && before.screen_share.lastFrame?.height === 720;
  let minimumContrast = before.screen_share.screenBandContrast ?? 0;
  let after = before;
  while (Date.now() - start < 3000) {
    await sleep(90);
    after = await sample();
    stable &&= after.screen_share.lastFrame?.width === 1280 && after.screen_share.lastFrame?.height === 720 &&
      after.screen_share.primary === before.screen_share.primary;
    minimumContrast = Math.min(minimumContrast, after.screen_share.screenBandContrast ?? 0);
  }
  const end = Date.now();
  const upstream = await publisherLayers(publisher.page);
  const wireFrames = shareFrameCosts(publisher, subscriber, upstream, {
    camera: after.camera, screen_share: after.screen_share,
  }, start, end);
  const sharedFrames = after.screen_share.presented - before.screen_share.presented;
  const audioSamples = after.audio.samples - before.audio.samples;
  const observedShareEncoderBps = (await shareEncoderCeiling(publisher)).after;
  const preservedShare = observedShareEncoderBps === encoder.after && stable &&
    sharedFrames >= 12 && minimumContrast >= 100;
  console.log(`R1_V1_SHARE_ENCODER_DIAGNOSTIC engine=${engine} ${JSON.stringify({
    encoder, observedShareEncoderBps, sharedFrames, audioSamples, minimumContrast, preservedShare, wireFrames, upstream,
  })}`);
}

async function verifySharePriority({ publisher, subscriber, engine, sample, initial, encoder }) {
  let passed = true;
  const repairs = await subscriber.page.evaluate(() =>
    Object.fromEntries([...window.fixturePeers[0].currentRemoteDescription.sdp.matchAll(/^a=ssrc-group:FID (\d+) (\d+)\s*$/gm)]
      .map(match => [match[1], Number(match[2])])));
  const measure = () => ({ at: performance.now(), streams: subscriber.feedback.downloadTraffic() });
  const publisherPath = () => {
    if (!publisher.weakLink || !publisher.feedback) return undefined;
    const { upload, download } = publisher.weakLink.snapshot();
    const feedback = publisher.feedback.snapshot();
    return {
      at: Date.now(),
      upload: { packets: upload.packets, forwarded: upload.forwarded, forwardedBytes: upload.forwardedBytes,
        overflowDrops: upload.overflowDrops, randomDrops: upload.randomDrops, bitsPerSecond: upload.bitsPerSecond },
      download: { packets: download.packets, forwarded: download.forwarded,
        overflowDrops: download.overflowDrops, randomDrops: download.randomDrops },
      feedback: { numberedUpload: feedback.upload.numbered, downloadTwcc: feedback.download.twcc },
    };
  };
  for (const [phase, cap, cameraWidth] of [['down', 240000, 320], ['up', 2000000, 640]]) {
    const changedAt = Date.now();
    subscriber.weakLink.setDownloadRate(cap);
    if (phase === 'up' && encoder) await shareEncoderCeiling(publisher, encoder.before);
    const linkBefore = subscriber.weakLink.snapshot();
    const trafficBefore = measure();
    const publisherPathBefore = publisherPath();
    const publisherAtChange = publisherLayers(publisher.page).then(value => ({ value }), error => ({ error }));
    const satisfies = current => current.camera.lastFrame?.width === cameraWidth &&
      current.screen_share.lastFrame?.width === 1280 && current.screen_share.screenBandContrast >= 100;
    let before;
    let shareDropped = false;
    let healthyStayedHigh = true;
    while (Date.now() - changedAt < 12000) {
      before = await sample();
      if (before.screen_share.lastFrame?.width !== 1280) shareDropped = true;
      if (initial.healthy) healthyStayedHigh &&= healthyShareHigh(before.healthy, initial.healthy);
      if (satisfies(before) && before.camera.lastFrame.at >= changedAt) break;
      await sleep(90);
    }
    const reachedMs = Date.now() - changedAt;
    const matched = satisfies(before) && before.camera.lastFrame.at >= changedAt;
    const trafficWindow = measure();
    const windowStartedAt = Date.now();
    const linkWindowStart = subscriber.weakLink.snapshot().download;
    const publisherPathWindowStart = publisherPath();
    const publisherStart = publisherLayers(publisher.page);
    // Keep browser statistics off the receiver's window loop and preserve any sampling error.
    const publisherStartResult = publisherStart.then(value => ({ value }), error => ({ error }));
    for (const end = performance.now() + 3000; performance.now() < end; await sleep(100)) {
      const current = await sample();
      if (current.screen_share.lastFrame?.width !== 1280) shareDropped = true;
      if (initial.healthy) healthyStayedHigh &&= healthyShareHigh(current.healthy, initial.healthy);
    }
    const after = await sample();
    const trafficAfter = measure();
    const windowEndedAt = Date.now();
    const linkWindowEnd = subscriber.weakLink.snapshot().download;
    const publisherPathAfter = publisherPath();
    const cameraFrames = after.camera.presented - before.camera.presented;
    const sharedFrames = after.screen_share.presented - before.screen_share.presented;
    const audioSamples = after.audio.samples - before.audio.samples;
    const [publisherChangeSample, publisherStartSample, upstream] = await Promise.all([
      publisherAtChange, publisherStartResult, publisherLayers(publisher.page),
    ]);
    if (publisherChangeSample.error) throw publisherChangeSample.error;
    if (publisherStartSample.error) throw publisherStartSample.error;
    const upstreamAtChange = publisherChangeSample.value;
    const upstreamAtWindowStart = publisherStartSample.value;
    verifyOpusPacketTime(engine, phase, upstreamAtWindowStart, upstream);
    const encodedWidths = new Set(upstream.layers.filter(layer => layer.frames > 0).map(layer => layer.width));
    const linkAfter = subscriber.weakLink.snapshot();
    const shareEncoderDiagnosticBps = encoder && (phase === 'down' ? encoder.after : encoder.before);
    const observedShareEncoderBps = encoder && (await shareEncoderCeiling(publisher)).after;
    const healthy = initial.healthy ?
      healthyShareWindow(before.healthy, after.healthy, initial.healthy, healthyStayedHigh) : undefined;
    const valid = (!healthy || healthy.passed) &&
      matched && !shareDropped && satisfies(after) && after.camera.primary === initial.camera.primary &&
      after.screen_share.primary === initial.screen_share.primary && cameraFrames >= 12 && sharedFrames >= 12 &&
      after.audio.playing && after.audio.toneDb > -65 && audioSamples >= 24000 &&
      after.audio.inboundIds.join(',') === initial.audio.inboundIds.join(',') &&
      [320, 640, 1280].every(width => encodedWidths.has(width)) && linkAfter.download.bitsPerSecond === cap &&
      observedShareEncoderBps === shareEncoderDiagnosticBps;
    passed &&= valid;
    const wireFrames = shareFrameCosts(publisher, subscriber, upstream, {
      camera: after.camera, screen_share: after.screen_share,
    }, windowStartedAt, windowEndedAt);
    console.log(`R1_V1_SHARE_PRIORITY engine=${engine} ${JSON.stringify({ phase, cap, reachedMs, matched, shareDropped,
      cameraFrames, sharedFrames, audioSamples, valid, upstreamAtChange, upstreamAtWindowStart, upstream, wireFrames, before, after, linkBefore, linkAfter,
      linkWindowStart, linkWindowEnd, trafficBefore, trafficWindow, trafficAfter, repairs, changedAt, windowStartedAt, windowEndedAt,
      publisherPathBefore, publisherPathWindowStart, publisherPathAfter,
      shareEncoderDiagnosticBps, observedShareEncoderBps, speechEncodingDiagnostic: withShareSpeechProbe, healthy })}`);
  }
  return passed;
}

async function verifyVideo([publisher, subscriber, observer], engine) {
  if (withShareCoexist) return verifyShareCoexist([publisher, subscriber, observer], engine);
  const source = withShare ? 'screen_share' : 'camera';
  const videoCodec = withH264 ? 'h264' : 'vp8';
  const adaptive = Boolean(observer);
  const simulcast = withSimulcast || adaptive;
  const width = simulcast ? 640 : 320;
  const height = simulcast ? 360 : 240;
  await observeVideo(subscriber);
  if (observer) await observeVideo(observer);
  const publish = () => publisher.page.evaluate(async ({ source, videoCodec, width, height, simulcast, adaptive, mainSource }) => {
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
    if (mainSource) {
      const config = { codec: 'avc1.4d001f', width, height, framerate: 15, bitrate: 600000,
        avc: { format: 'annexb' }, hardwareAcceleration: 'prefer-hardware' };
      if (!(await VideoEncoder.isConfigSupported(config)).supported) throw new Error('Chromium WebCodecs Main encoder unavailable');
      const frames = [];
      let encoderError;
      const encoder = new VideoEncoder({
        output(chunk) {
          const bytes = new ArrayBuffer(chunk.byteLength);
          chunk.copyTo(bytes);
          frames.push(bytes);
        },
        error(error) { encoderError = error.message; },
      });
      try {
        encoder.configure(config);
        for (let index = 0; index < 24; index++) {
          draw();
          const frame = new VideoFrame(canvas, { timestamp: index * 66667 });
          encoder.encode(frame, { keyFrame: true });
          frame.close();
        }
        await encoder.flush();
        if (encoderError || frames.length !== 24) throw new Error(encoderError ?? 'Main encoder missed the fixture frames');
      } finally {
        if (encoder.state !== 'closed') encoder.close();
      }
      window.fixtureH264MainFrames = frames;
    }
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
      ).then(publication => {
        if (mainSource) {
          const sender = window.fixturePeers[0].getSenders().find(sender => sender.track?.id === track.id);
          if (!window.fixtureInstallH264Main(sender)) throw new Error('The actual published sender could not install Main WebCodecs frames');
        }
        return publication.trackSid;
      }),
      new Promise((_, reject) => setTimeout(() => reject(new Error(`SDK ${source} publish timed out`)), 10_500)),
    ]);
  }, { source, videoCodec, width, height, simulcast, adaptive, mainSource: withH264MainSource }).catch(async error => {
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
  if (withAsymmetricHigh) {
    console.log(`R1_V1_H264_PUBLISH_LEVEL engine=${engine} ${JSON.stringify(await h264VideoNegotiation(publisher.page, 'sender'))}`);
  }
  await waitForPublication(sid, true);
  if (!withFullReconnect) {
    assert.equal((await videoStats(subscriber.page)).received, 0, `${engine} ${source} leaked before subscription`);
  }
  const subscribe = value => subscriber.page.evaluate(({ sid, value }) => {
    const participant = [...window.fixtureRoom.remoteParticipants.values()]
      .find(entry => entry.trackPublications.has(sid));
    participant.trackPublications.get(sid).setSubscribed(value);
  }, { sid, value });
  const play = async attachment => {
    if (!withFullReconnect) await subscribe(true);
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
  if (withFullReconnect) return;
  if (withH264Sps) {
    const sample = await subscriber.page.evaluate(() => ({
      sps: window.fixtureH264Sps,
      receiveCapabilities: RTCRtpReceiver.getCapabilities('video').codecs.filter(codec => codec.mimeType.toLowerCase() === 'video/h264')
        .map(codec => codec.sdpFmtpLine),
    }));
    const sendCapabilities = await publisher.page.evaluate(() => RTCRtpSender.getCapabilities('video').codecs
      .filter(codec => codec.mimeType.toLowerCase() === 'video/h264').map(codec => codec.sdpFmtpLine));
    console.log(`R1_V1_H264_SPS engine=${engine} ${JSON.stringify({ fmtp: initial.fmtp, ...sample, sendCapabilities })}`);
    assert.ok(sample.sps.some(item => item.profile), `${engine} must report an SPS from a real received frame`);
    if (withH264MainSource) {
      assert.ok(sample.sps.some(item => item.profile?.startsWith('4d') && !(Number.parseInt(item.profile.slice(2, 4), 16) & 0x80)),
        `${engine} must receive an actual Main-profile SPS from the encoded source`);
      assert.equal(await publisher.page.evaluate(() => window.fixtureMainWorkerError ?? null), null);
    }
  }
  if (withAsymmetricHigh) {
    const [send, receive] = await Promise.all([h264VideoNegotiation(publisher.page, 'sender'),
      h264VideoNegotiation(subscriber.page, 'receiver')]);
    console.log(`R1_V1_H264_ASYMMETRY engine=${engine} ${JSON.stringify({ publisher: send, subscriber: receive })}`);
  }
  if (observer) {
    await verifyAdaptiveLayers(engine, sid, publisher, subscriber, observer);
    return;
  }
  if (withSimulcast) await verifyLayerSettings(engine, sid, publisher, subscriber, await videoStats(subscriber.page));
  if (subscriber.wire) await verifyRtxLoss(subscriber, engine);
  if (subscriber.wire && withRtxRetry && engine === 'rust') await verifyRtxRetry(subscriber, engine);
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

async function h264VideoNegotiation(page, direction) {
  return page.evaluate(direction => {
    const peer = window.fixturePeers[0];
    const transceiver = peer.getTransceivers().find(value => value.mid != null && value[direction].track?.kind === 'video');
    const linesFor = description => {
      const section = description?.sdp.split(/(?=^m=)/m).find(part =>
        part.split(/\r?\n/).includes(`a=mid:${transceiver?.mid}`));
      return (section?.match(/^a=fmtp:\d+ .*profile-level-id=[0-9a-f]{6}[^\r\n]*/gmi) ?? []);
    };
    const local = linesFor(peer.currentLocalDescription);
    const remote = linesFor(peer.currentRemoteDescription);
    const level = lines => lines.length === 1 && /level-asymmetry-allowed=1/i.test(lines[0]) ?
      /profile-level-id=([0-9a-f]{6})/i.exec(lines[0])?.[1] : null;
    const localLevel = level(local);
    const remoteLevel = level(remote);
    return { local, remote, asymmetric: Boolean(localLevel && remoteLevel && localLevel !== remoteLevel) };
  }, direction);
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

async function verifyRtxRetry({ page, wire }, engine) {
  const before = await videoStats(page);
  const format = await negotiatedRtxFormat(page, before, engine, 'downlink');
  wire.arm(format, { dropFirstRepair: true });
  for (const end = performance.now() + 5500; performance.now() < end; await sleep(60)) {
    const after = await videoStats(page);
    const trace = wire.snapshot();
    if (trace.repairAttempts.length === 2 && after.nacks > before.nacks && after.presented >= before.presented + 8) {
      const [first, second] = trace.repairAttempts;
      assert.notEqual(first.sequence, second.sequence, 'the proxy must observe a new RTX packet');
      console.log(`R1_V1_RTX_RETRY engine=${engine} ${JSON.stringify({ dropped: trace.dropped, repairs: trace.repairs,
        retryGapMs: second.at - first.at, nacks: after.nacks - before.nacks, presented: after.presented - before.presented })}`);
      return;
    }
  }
  assert.fail(`${engine} did not retry after the first actual RTX was lost: ${JSON.stringify(wire.snapshot())}`);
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
let observerTrusted;
let publisherTrusted;
let go;
let rust;
let input;
async function freshJoinGrants(commands, engine, previousGrants, previousObserver) {
  console.log(`R1_V1_JOIN_GRANT_REQUEST engine=${engine}`);
  const reply = await commands.next();
  assert.ok(!reply.done, 'SDK trial must receive fresh authority grants');
  const { joinGrants, observerGrant } = JSON.parse(reply.value);
  assert.equal(joinGrants.length, previousGrants.length);
  assert.equal(Boolean(observerGrant), Boolean(previousObserver || withShareObserver));
  const now = Math.floor(Date.now() / 1000);
  const expected = previousObserver ? [...previousGrants, previousObserver] : previousGrants;
  const current = observerGrant ? [...joinGrants, observerGrant] : joinGrants;
  for (const [index, token] of current.entries()) {
    const latest = grantClaims(token);
    if (index < expected.length) {
      const previous = grantClaims(expected[index]);
      assert.equal(latest.sub, previous.sub);
      assert.deepEqual(latest.video, previous.video);
    } else {
      assert.ok(withShareObserver);
      assert.match(latest.sub, /^p_\d+_\d+$/);
      assert.ok(joinGrants.every(grant => latest.sub !== grantClaims(grant).sub));
      assert.deepEqual(latest.video, grantClaims(joinGrants[0]).video);
    }
    assert.ok(latest.exp > now && latest.exp - latest.nbf <= 30);
  }
  const previousExpired = expected.filter(token => grantClaims(token).exp <= now).length;
  console.log(`R1_V1_FRESH_GRANTS engine=${engine} actors=${current.length} previousExpired=${previousExpired}`);
  return { joinGrants, observerGrant };
}

async function verifyStandardMedia(commands) {
  let goGrants = tokens;
  let goVideoPassed;
  if (!goAdaptiveReference && !withNodeCapacity && !withShareObserver && !issuedTurn) {
    ({ joinGrants: goGrants } = await freshJoinGrants(commands, 'go', tokens, undefined));
    const goPeers = await joinBoth(trusted.browser, go.endpoint, 'go', goGrants, null);
    await startTurnFeedback('go', goPeers);
    if (withOpus) await verifyBidirectionalOpus(goPeers, 'go');
    if (withDataPolicy) await verifyDataPolicy(goPeers, 'go');
    if (withResume) await verifySoftResume(goPeers, 'go');
    if (withVp8 || withShare || withH264) goVideoPassed = await verifyVideo(goPeers, 'go');
    if (withIceRestart) await verifyIceRestart(goPeers, 'go');
    if (withFullReconnect) await verifyFullReconnect(goPeers, 'go', commands);
    await logTurnMedia('go', goPeers);
    if (!withShareCoexist) await observeWeakTurn('go', goPeers);
    for (const { page } of goPeers) {
      await page.evaluate(() => window.fixtureRoom.disconnect());
      await stopCoexistCapture(page);
      await page.close();
    }
  }
  const engine = goAdaptiveReference ? 'go' : 'rust';
  const testedEndpoint = goAdaptiveReference ? go.endpoint : rust.endpoint;
  const { joinGrants: testedGrants, observerGrant: testedObserverGrant } =
    await freshJoinGrants(commands, engine, goGrants, observerToken);
  const testedPeers = await joinBoth(trusted.browser, testedEndpoint, engine, testedGrants, testedObserverGrant);
  let [revoked] = testedPeers;
  const remaining = testedPeers[1];
  const goShareObserver = goAdaptiveReference && withShareObserver;
  await startTurnFeedback(engine, [revoked, remaining]);
  if (withOpus) await verifyBidirectionalOpus([revoked, remaining], engine);
  if (withDataPolicy) await verifyDataPolicy([revoked, remaining], engine);
  if (withRefresh) await waitForInitialExpiry(revoked, grantClaims(testedGrants[0]));
  if (withNodeCapacity) {
    console.log('R1_V1_CAPACITY_READY');
    const challenge = await commands.next();
    assert.ok(!challenge.done);
    const { capacityToken } = JSON.parse(challenge.value);
    assert.ok(capacityToken);
    const fresh = makeJoinUrl(testedEndpoint, '', capacityToken);
    const rejected = await Promise.all([handshakeStatus(fresh), handshakeStatus(fresh)]);
    console.log(`R1_V1_CAPACITY_FULL server=${engine} freshStatuses=${rejected.join(',')}`);
    assert.deepEqual(rejected, [503, 503]);
  }
  if (withResume || withNodeCapacity) await verifySoftResume([revoked, remaining], engine);
  const testedVideoPassed = withVp8 || withShare || withH264 ? await verifyVideo(testedPeers, engine) : undefined;
  if (withIceRestart) await verifyIceRestart(testedPeers, engine);
  if (withFullReconnect) await verifyFullReconnect(testedPeers, engine, commands);
  await logTurnMedia(engine, testedPeers);
  if (!hasObserver && !withShareCoexist) await observeWeakTurn(engine, testedPeers);
  let revokedSignal = revoked.resumeSockets.at(-1) ?? revoked.capture;
  const remainingSignal = remaining.resumeSockets.at(-1) ?? remaining.capture;
  assert.equal(revokedSignal.closedAt + remainingSignal.closedAt, 0);
  const originalSubscription = withRoomServiceSubscriptions ? await audioStats(remaining.page) : undefined;
  const participantTracks = withRoomServiceParticipantUpdate ?
    await Promise.all([fixtureMicrophone(revoked), fixtureMicrophone(remaining)]) : undefined;
  if (withRoomServiceMetadata) await Promise.all(testedPeers.map(({ page }) => page.evaluate(() => {
    window.fixtureMetadataEvents = [];
    window.fixtureRoom.on(window.LivekitClient.RoomEvent.RoomMetadataChanged,
      value => window.fixtureMetadataEvents.push(value ?? ''));
  })));
  const goPublisherEgress = goShareObserver ? await Promise.all(testedPeers.slice(1).map(goEgressScope)) : undefined;
  console.log(`R1_V1_JOIN_READY engine=${engine} peers=${testedPeers.length} checks=real-wss,stale-sid-fallback,join-before-answer,ice,dtls,srtp,roster`);
  if (goPartitionFirst) {
    assert.ok(goShareObserver);
    const outage = await commands.next();
    assert.ok(!outage.done, 'the authority partition must be injected while the original publisher is live');
    const { isolatedAt } = JSON.parse(outage.value);
    console.log(`R1_V1_GO_EGRESS_SCOPE ${JSON.stringify({
      phase: 'partition', startedAt: isolatedAt, receivers: goPublisherEgress,
    })}`);
    await observeReceiverCutoff(() => shareReceiverStats(testedPeers.slice(1)), isolatedAt, 'Go authority partition');
    console.log(`R1_V1_JOIN_ISOLATED mediaStopped=true wssClosed=${Boolean(revokedSignal.closedAt)}`);
  } else {
    if (withRoomServiceParticipantUpdate) {
      revokedSignal = await verifyParticipantUpdate(commands, testedEndpoint, revoked, remaining, participantTracks);
    }
    if (withRoomServiceRemove) {
      revoked = await verifyRoomServiceRemove(commands, trusted.browser, testedEndpoint, revoked, remaining, testedGrants[0]);
      revokedSignal = revoked.resumeSockets.at(-1) ?? revoked.capture;
    }
    if (withRoomServiceMetadata) {
      revokedSignal = await verifyRoomServiceMetadata(commands, [revoked, remaining]);
    }
    if (withRoomServiceMute) {
      const admin = await commands.next();
      assert.ok(!admin.done && JSON.parse(admin.value).muted === true);
      await verifyRoomServiceMute(revoked, remaining);
    }
    if (withRoomServiceSubscriptions) {
      assert.ok(originalSubscription.playing && originalSubscription.inboundIds.length > 0);
      await verifyRoomServiceSubscriptions(commands, revoked, remaining, originalSubscription);
    }
    const reply = await commands.next();
    assert.ok(!reply.done, 'fixture must perform actual session revocation');
    const { revokedAt, revokedToken, replacementToken } = JSON.parse(reply.value);
    const sampleRevokedMedia = () => shareReceiverStats(testedPeers.slice(1));
    const closeAfterMs = goShareObserver ? undefined : await observedClose(revokedSignal, revokedAt, 'revocation');
    if (goShareObserver) {
      console.log(`R1_V1_GO_EGRESS_SCOPE ${JSON.stringify({ phase: 'logout', startedAt: revokedAt, receivers: goPublisherEgress })}`);
      await observeReceiverCutoff(sampleRevokedMedia, revokedAt, 'Go logout');
      await verifyRevokedResume(testedEndpoint, revoked.sid, revokedToken);
    }
    if (withRefresh) {
      const refresh = revoked.capture.refreshes.findLast(candidate => candidate.exp * 1000 > Date.now());
      assert.ok(refresh, 'the rejected refresh token must remain within its signed lifetime');
      await verifyRevokedResume(testedEndpoint, revoked.sid, refresh.token);
      console.log('R1_V1_REFRESH_REVOKED stillWithinTokenLifetime=true upgraded=false status=403');
    } else if (withResume || withFullReconnect || withNodeCapacity || withRoomServiceMetadata || withRoomServiceRemove || withRoomServiceParticipantUpdate) {
      await verifyRevokedResume(testedEndpoint, revoked.sid, revokedToken);
    }
    if (!goShareObserver) {
      await remaining.page.waitForFunction(count => window.fixtureRoom.remoteParticipants.size === count &&
        window.fixtureRoom.state === 'connected', testedPeers.length - 2, { timeout: 3000 });
    }
    if (withOpus && !goShareObserver) {
      const before = await audioStats(remaining.page);
      await new Promise(resolve => setTimeout(resolve, 850));
      const after = await audioStats(remaining.page);
      assert.ok(!after.received || after.received === before.received, 'revoked publisher RTP must stop');
      console.log('R1_V1_OPUS revokedSourceRtpStopped=true');
    }
    let goSurvivorOpus;
    if (goShareObserver) {
      const observer = testedPeers[2];
      const microphone = await fixtureMicrophone(remaining);
      assert.ok(microphone);
      const before = await audioStats(observer.page);
      await subscribeFixtureOpus(observer, microphone, true);
      let after;
      for (const deadline = performance.now() + 4000; performance.now() < deadline; await sleep(75)) {
        after = await audioStats(observer.page);
        if (after.playing && after.samples - before.samples >= 24000) break;
      }
      assert.ok(after?.playing && after.samples - before.samples >= 24000,
        'the surviving microphone must reach the observer before testing partition');
      goSurvivorOpus = after.inboundSsrcs.filter(ssrc => !before.inboundSsrcs.includes(ssrc));
    } else if (withShareCoexist && testedPeers.length === 3) {
      const before = await sampleRevokedMedia();
      await sleep(850);
      const after = await sampleRevokedMedia();
      assert.ok(after.every((track, index) => !track.received || track.received === before[index].received),
        'publisher audio, camera and screen RTP must stop at both receivers');
      console.log('R1_V1_SHARE_REVOKED observers=2 camera=true screen=true opus=true');
    } else if (withVp8 || withShare || withH264) {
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
    if (withNodeCapacity) {
      assert.ok(replacementToken);
      const replacementClaims = JSON.parse(Buffer.from(replacementToken.split('.')[1], 'base64url'));
      const replacement = await browserJoin(trusted.browser, testedEndpoint, replacementToken, replacementClaims, 'replacement');
      await verifyOpus([replacement, remaining], engine, 'replacement-to-survivor');
      console.log('R1_V1_CAPACITY_REUSED newSession=true actualOpus=true');
    }
    const revocation = goShareObserver ? `mediaStopped=true wssClosed=${Boolean(revokedSignal.closedAt)}` :
      `closeAfterMs=${closeAfterMs} survivorRoster=${testedPeers.length - 2}`;
    console.log(`R1_V1_JOIN_REVOKED ${revocation} survivorHeartbeat=true`);
    const outage = await commands.next();
    assert.ok(!outage.done, 'fixture must isolate the real authority');
    const { isolatedAt } = JSON.parse(outage.value);
    if (goShareObserver) {
      console.log(`R1_V1_GO_EGRESS_SCOPE ${JSON.stringify({
        phase: 'partition', startedAt: isolatedAt, receivers: [{ opus: goSurvivorOpus }],
      })}`);
      await observeReceiverCutoff(async () => [await audioStats(testedPeers[2].page)], isolatedAt, 'Go authority partition');
      console.log(`R1_V1_JOIN_ISOLATED mediaStopped=true wssClosed=${Boolean(remainingSignal.closedAt)}`);
    } else {
      const isolatedCloseMs = await observedClose(remainingSignal, isolatedAt, 'authority partition');
      console.log(`R1_V1_JOIN_ISOLATED closeAfterMs=${isolatedCloseMs}`);
    }
    if (withShareCoexist) {
      const outcomes = goAdaptiveReference || withShareObserver ? [testedVideoPassed] : [goVideoPassed, testedVideoPassed];
      assert.ok(outcomes.every(outcome => outcome === true), `each engine must meet camera and screen QoE checks: ${outcomes}`);
    }
  }
}

async function encodePionHighFrames() {
  const page = await trusted.browser.newPage();
  try {
    await page.goto(`http://127.0.0.1:${web.address().port}/`);
    return await page.evaluate(async () => {
      const config = { codec: 'avc1.64001f', width: 320, height: 240, framerate: 15, bitrate: 600000,
        avc: { format: 'annexb' }, hardwareAcceleration: 'prefer-hardware' };
      if (!(await VideoEncoder.isConfigSupported(config)).supported) throw Error('Actual High WebCodecs input is unavailable');
      const canvas = document.createElement('canvas');
      canvas.width = config.width;
      canvas.height = config.height;
      const context = canvas.getContext('2d');
      const frames = [];
      let encoderError;
      const encoder = new VideoEncoder({ output(chunk) {
        const bytes = new Uint8Array(chunk.byteLength);
        chunk.copyTo(bytes);
        let binary = '';
        for (const byte of bytes) binary += String.fromCharCode(byte);
        frames.push(btoa(binary));
      }, error(error) { encoderError = error.message; } });
      try {
        encoder.configure(config);
        for (let index = 0; index < 16; index++) {
          context.fillStyle = index % 2 ? '#aa3311' : '#1166bb';
          context.fillRect(0, 0, config.width, config.height);
          const frame = new VideoFrame(canvas, { timestamp: index * 66667 });
          encoder.encode(frame, { keyFrame: true });
          frame.close();
        }
        await encoder.flush();
        if (encoderError || frames.length !== 16) throw Error(encoderError ?? 'High encoder missed fixture frames');
        let decoded = 0;
        let decoderError;
        const decoder = new VideoDecoder({ output(frame) { decoded++; frame.close(); },
          error(error) { decoderError = error.message; } });
        try {
          decoder.configure({ codec: config.codec, codedWidth: config.width, codedHeight: config.height });
          for (const [index, sample] of frames.entries()) {
            decoder.decode(new EncodedVideoChunk({ type: 'key', timestamp: index * 66667,
              data: Uint8Array.from(atob(sample), char => char.charCodeAt(0)) }));
          }
          await decoder.flush();
          if (decoderError || decoded !== frames.length) throw Error(decoderError ?? `High source only decoded ${decoded} frames`);
        } finally { if (decoder.state !== 'closed') decoder.close(); }
        return frames;
      } finally { if (encoder.state !== 'closed') encoder.close(); }
    });
  } finally { await page.close(); }
}

function startPionHigh(engine, endpoint, token, frames) {
  const child = spawn(pionHighPublisher, [], { windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'] });
  const observed = {};
  let ended;
  const lines = createInterface({ input: child.stdout });
  lines.on('line', line => {
    const match = /^PION_HIGH_(OFFER|ANSWER|READY|SENT|CLOSED) (.+)$/.exec(line);
    if (!match) return;
    observed[match[1]] = JSON.parse(match[2]);
    if (match[1] === 'CLOSED') observed.closedAt = observed.CLOSED.at;
    console.log(`R1_V1_PION_${match[1]} engine=${engine} ${match[2]}`);
  });
  child.on('error', error => { ended = error.message; });
  child.on('close', (code, signal) => { ended = code ?? signal; });
  child.stdin.on('error', error => { ended = error.message; });
  child.stdin.end(JSON.stringify({ endpoint: endpoint.href.replace('https:', 'wss:'), token, root: join(certificate, 'root.pem'),
    profile: pionHighProfile, frames }));
  return { observed, async wait() {
    for (const deadline = performance.now() + 17000; performance.now() < deadline; await sleep(40)) {
      if (observed.READY) return observed.READY.track;
      if (ended !== undefined) throw Error(`Native publisher exited before actual media connection: ${ended}`);
    }
    throw Error('Native publisher did not complete signaling and ICE/DTLS');
  }, close() { lines.close(); child.kill(); } };
}

function describeAccessUnit(data) {
  const bytes = Buffer.from(data, 'base64');
  const { format, nals } = h264FrameNals(bytes);
  return { format, nals: nals.map(({ type, offset, length }) => {
    let end = offset + length;
    while (end > offset + 1 && bytes[end - 1] === 0) end--;
    return { type, bytes: end - offset, sha256: createHash('sha256').update(bytes.subarray(offset, end)).digest('hex') };
  }) };
}

async function checkPionAccessUnits(reader, frames) {
  const source = frames.map(describeAccessUnit);
  const sourceSlices = new Set(source.flatMap(frame => frame.nals.filter(nal => nal.type === 1 || nal.type === 5).map(nal => nal.sha256)));
  const access = await reader.page.evaluate(async () => {
    const received = window.fixtureH264AccessUnits ?? [];
    async function replay(forceKey) {
      if (!received.length) return { decoded: 0, errors: [] };
      let decoded = 0;
      const errors = [];
      const decoder = new VideoDecoder({ output(frame) { decoded++; frame.close(); }, error(error) { errors.push(error.message); } });
      try {
        decoder.configure({ codec: 'avc1.64001f', codedWidth: 320, codedHeight: 240 });
        for (const [index, frame] of received.entries()) {
          decoder.decode(new EncodedVideoChunk({ type: forceKey ? 'key' : frame.type, timestamp: index * 66667,
            data: Uint8Array.from(atob(frame.data), char => char.charCodeAt(0)) }));
        }
        await decoder.flush();
      } catch (error) { errors.push(error.message); }
      finally { if (decoder.state !== 'closed') decoder.close(); }
      return { decoded, errors };
    }
    const originalTypes = await replay(false);
    const asKey = await replay(true);
    return { received, originalTypes, asKey };
  });
  return {
    source: source.slice(0, 2),
    received: access.received.map(({ type, timestamp, data }) => {
      const unit = describeAccessUnit(data);
      return { type, timestamp, ...unit, matchedSourceSlices: unit.nals.filter(nal => sourceSlices.has(nal.sha256)).length };
    }),
    replay: { originalTypes: access.originalTypes, asKey: access.asKey },
  };
}

async function verifyPionHigh(commands) {
  assert.ok(withH264Sps);
  assert.ok(['64001f', '640033'].includes(pionHighProfile));
  const frames = await encodePionHighFrames();
  const profiles = [...new Set(frames.flatMap(frame => spsFromH264Frame(Buffer.from(frame, 'base64')).sps))];
  assert.ok(profiles.length && profiles.every(profile => profile.startsWith('64')));
  console.log(`R1_V1_PION_SOURCE ${JSON.stringify({ frames: frames.length, sps: profiles, profile: pionHighProfile })}`);
  let prior = tokens;
  let goPassed = true;
  for (const [engine, { endpoint }] of [['go', go], ['rust', rust]]) {
    const { joinGrants } = await freshJoinGrants(commands, engine, prior, undefined);
    prior = joinGrants;
    const reader = await browserJoin(trusted.browser, endpoint, joinGrants[1], grantClaims(joinGrants[1]), 'subscriber');
    const publisher = startPionHigh(engine, endpoint, joinGrants[0], frames);
    const cameraStats = () => videoStats(reader.page, 'camera');
    try {
      await observeVideo(reader, 'camera');
      const track = await publisher.wait();
      await reader.page.waitForFunction(id => [...window.fixtureRoom.remoteParticipants.values()]
        .some(peer => peer.trackPublications.has(id)), track, { timeout: 5000 });
      await reader.page.evaluate(id => [...window.fixtureRoom.remoteParticipants.values()]
        .find(peer => peer.trackPublications.has(id)).trackPublications.get(id).setSubscribed(true), track);
      let video;
      for (const deadline = performance.now() + 6000; performance.now() < deadline; await sleep(60)) {
        video = await cameraStats();
        if (video.presented >= 6 && video.frames >= 6 && video.changed === 2 &&
            video.mime === 'video/h264' && video.width === 320 && video.height === 240) break;
      }
      assert.ok(video?.presented >= 6 && video.frames >= 6 && video.changed === 2 &&
        video.mime === 'video/h264' && video.width === 320 && video.height === 240,
        `Native publication did not reach decoded Chromium: ${JSON.stringify(video)}`);
      const sps = await reader.page.evaluate(() => window.fixtureH264Sps);
      const observedSps = sps.filter(item => item.profile);
      assert.ok(observedSps.length && observedSps.every(item => item.profile.startsWith('6400') &&
        Number.parseInt(item.profile.slice(4), 16) <= 0x1f), 'Received High SPS must fit the Chromium receiver level');
      const receiverFmtp = Object.fromEntries(video.fmtp.split(';').map(part => part.trim().split('=')));
      assert.equal(receiverFmtp['profile-level-id'], '64001f');
      assert.equal(receiverFmtp['packetization-mode'], '1');
      console.log(`R1_V1_H264_SPS engine=${engine} ${JSON.stringify({ fmtp: video.fmtp, sps })}`);
      const { OFFER: offer, ANSWER: answer } = publisher.observed;
      const highModeOne = line => line.includes('packetization-mode=1') && line.includes('level-asymmetry-allowed=1');
      assert.ok(offer?.some(line => highModeOne(line) && line.includes(`profile-level-id=${pionHighProfile}`)));
      const answerLevels = engine === 'go' && pionHighProfile === '640033' ? ['64001f', '640033'] : ['64001f'];
      assert.ok(answer?.some(line => highModeOne(line) && answerLevels.some(level => line.includes(`profile-level-id=${level}`))));
      const asymmetric = pionHighProfile === '640033' && answer.some(line => line.includes('profile-level-id=64001f'));
      console.log(`R1_V1_PION_HIGH_NEGOTIATION engine=${engine} ${JSON.stringify({ offer, answer, asymmetric,
        decoded: video.frames, presented: video.presented, colors: video.changed })}`);
      if (engine === 'rust') {
        console.log('R1_V1_JOIN_READY engine=rust peers=2 checks=native-wss,h264,ice,dtls,srtp');
        const reply = await commands.next();
        assert.ok(!reply.done);
        const { revokedAt } = JSON.parse(reply.value);
        console.log(`R1_V1_PION_REVOKED_AT ${revokedAt}`);
        const closeAfterMs = await observedClose(publisher.observed, revokedAt, 'native publisher revocation');
        await observeReceiverCutoff(async () => [await cameraStats()], revokedAt, 'Pion High revocation');
        console.log(`R1_V1_JOIN_REVOKED closeAfterMs=${closeAfterMs} native=true`);
        const outage = await commands.next();
        assert.ok(!outage.done);
        const { isolatedAt } = JSON.parse(outage.value);
        const isolatedCloseMs = await observedClose(reader.capture, isolatedAt, 'Chromium authority partition');
        console.log(`R1_V1_JOIN_ISOLATED closeAfterMs=${isolatedCloseMs}`);
      }
    } catch (error) {
      console.error(`R1_V1_PION_HIGH_ERROR engine=${engine} ${error.message}`);
      const roster = await reader.page.evaluate(() => ({ sps: window.fixtureH264Sps,
        participants: [...window.fixtureRoom.remoteParticipants.values()]
          .map(peer => ({ tracks: [...peer.trackPublications.values()].map(track => ({ kind: track.kind, sid: track.trackSid })) })) }))
        .catch(() => null);
      console.log(`R1_V1_PION_READER engine=${engine} ${JSON.stringify({ roster, signals: reader.capture.frames.slice(-12) })}`);
      const access = await checkPionAccessUnits(reader, frames).catch(accessError => ({ error: accessError.message }));
      console.log(`R1_V1_PION_ACCESS_UNITS engine=${engine} ${JSON.stringify(access)}`);
      if (access.received?.length) {
        const detached = await reader.page.evaluate(() => {
          const receiver = window.fixturePeers[0].getReceivers().find(receiver => receiver.track?.kind === 'video' && receiver.transform);
          if (!receiver) return false;
          receiver.transform = null;
          return receiver.transform === null;
        }).catch(error => error.message);
        await sleep(1400);
        const afterDetach = await cameraStats().catch(() => null);
        console.log(`R1_V1_PION_TRANSFORM_DETACH engine=${engine} ${JSON.stringify({ detached, afterDetach })}`);
      }
      if (engine === 'rust') throw error;
      goPassed = false;
    } finally { publisher.close(); await reader.page.close(); }
  }
  assert.ok(goPassed, 'The reference must complete the native asymmetric media path');
}

try {
  go = await relay(endpoints.goA);
  rust = await relay(endpoints.rustA);
  const browserOptions = {
    executablePath: process.env.SYNCWAVE_RTC_R1_CHROMIUM,
    timeout: 10000,
    args: ['--allow-loopback-in-peer-connection', '--host-resolver-rules=MAP turn.syncwave.test 127.0.0.1', '--no-proxy-server'],
  };
  const rootCertificate = join(certificate, 'root.cer');
  trusted = await launchWithTurnFixtureTrust(chromium, browserOptions, rust.endpoint, rootCertificate);
  await verifyMissingResume(trusted.browser, go.endpoint);
  await verifyMissingResume(trusted.browser, rust.endpoint);
  if (withShareObserver) {
    observerTrusted = await launchWithTurnFixtureTrust(chromium, browserOptions, rust.endpoint, rootCertificate);
    if (isolateSharePublisher) {
      publisherTrusted = await launchWithTurnFixtureTrust(chromium, browserOptions, rust.endpoint, rootCertificate);
    }
    console.log(`R1_V1_SHARE_BROWSER_PROCESSES publisher=${publisherTrusted ? 'independent' : 'shared-with-shaped'} observer=independent`);
  }
  input = createInterface({ input: process.stdin });
  const commands = input[Symbol.asyncIterator]();
  if (pionHighPublisher) await verifyPionHigh(commands);
  else await verifyStandardMedia(commands);
} catch (error) {
  console.error(error.stack);
  throw error;
} finally {
  input?.close();
  try {
    if (withShareCoexist) {
      const pages = [trusted, observerTrusted, publisherTrusted].flatMap(context => context?.browser.pages() ?? []);
      await Promise.all(pages.map(stopCoexistCapture));
    }
  } finally {
    try { await Promise.all([trusted?.dispose(), observerTrusted?.dispose(), publisherTrusted?.dispose()]); }
    finally {
      web.closeAllConnections();
      await Promise.all(wireProbes.map(probe => probe.close()));
      await Promise.all(weakTurnCleanup.map(cleanup => cleanup()));
      await Promise.all([go?.close(), rust?.close(), new Promise(resolve => web.close(resolve))]);
    }
  }
}
