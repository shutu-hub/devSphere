import assert from 'node:assert/strict';
import { createHash, randomBytes, X509Certificate } from 'node:crypto';
import { execFile, spawn } from 'node:child_process';
import { createSocket } from 'node:dgram';
import { readFile, realpath, rm, writeFile } from 'node:fs/promises';
import http from 'node:http';
import https from 'node:https';
import { createConnection, createServer } from 'node:net';
import path from 'node:path';
import { createInterface } from 'node:readline';
import test from 'node:test';
import tls from 'node:tls';
import { promisify } from 'node:util';
import { _electron as electron } from 'playwright';
import { contrast } from './contrast.mjs';
import { observeWeakTurnMedia, startWeakTurnLink, verifyWeakTurnBurst, verifyWeakTurnNatRebind, waitForWeakTurnOutput, weakTurnObservation, weakTurnProfile } from './rtc-p0/weak-turn-link.mjs';
import { recordWeakTurnSetup, startWeakTurnSetupTrace, warmIsolatedDesktopPeer } from './rtc-p0/weak-turn-setup.mjs';
import { runLatencyTrials } from './rtc-p0/weak-latency-trials.mjs';

const turnMode = process.env.SYNCWAVE_RTC_DESKTOP_TURN_MODE;
const turnRestartProbe = process.env.SYNCWAVE_RTC_DESKTOP_TURN_RESTART;
const weakTurnProbe = process.env.SYNCWAVE_RTC_DESKTOP_TURN_WEAKNET;
const weakTurnNatRebind = process.env.SYNCWAVE_RTC_DESKTOP_TURN_NAT_REBIND === 'true';
const weakTurnWarmup = process.env.SYNCWAVE_RTC_DESKTOP_TURN_WARMUP;
const latencyTrials = Number(process.env.SYNCWAVE_RTC_DESKTOP_LATENCY_TRIALS ?? 0);
const latencyVideoOnly = process.env.SYNCWAVE_RTC_DESKTOP_LATENCY_VIDEO_ONLY === 'true';
const cameraEnduranceCycles = Number(process.env.SYNCWAVE_RTC_DESKTOP_CAMERA_ENDURANCE ?? 0);
const healthyDirect = process.env.SYNCWAVE_RTC_DESKTOP_HEALTHY_DIRECT === 'true';
const turnOutageMs = Number(process.env.SYNCWAVE_RTC_DESKTOP_TURN_OUTAGE_MS ?? '2400');
const failoverMode = process.env.SYNCWAVE_RTC_DESKTOP_FAILOVER === 'true';
const failoverMuted = process.env.SYNCWAVE_RTC_DESKTOP_FAILOVER_MUTED === 'true';
const failoverPartition = process.env.SYNCWAVE_RTC_DESKTOP_FAILOVER_PARTITION === 'true';
const rustDesktopSfu = process.env.SYNCWAVE_RTC_DESKTOP_RUST_SFU === 'true';
const rustTurnProbe = process.env.SYNCWAVE_RTC_DESKTOP_RUST_TURN_PROBE;
const rustTurnPinnedLeaf = process.env.SYNCWAVE_RTC_DESKTOP_RUST_TURN_PINNED_LEAF === 'true';
const drainMode = process.env.SYNCWAVE_RTC_DESKTOP_DRAIN === 'true';
const engineRollback = process.env.SYNCWAVE_RTC_DESKTOP_ENGINE_ROLLBACK === 'true';
const turnDomain = 'turn.syncwave.test';
const turnUrl = `turns:${turnDomain}:443?transport=tcp`;
const checkCallLayout = process.env.SYNCWAVE_RTC_UI_VERIFY === 'true';

async function captureCallSurface(page, state) {
  const directory = process.env.SYNCWAVE_RTC_UI_EVIDENCE;
  if (!directory) return;
  if (state === 'connected-video' || state.startsWith('video-') || state === 'shared-window' || state === 'group-video') {
    const track = page.locator('video[data-rtc-remote-video]').first();
    await track.waitFor({ state: 'visible' });
    const presented = await track.evaluate(video => new Promise(resolve => {
      const deadline = setTimeout(() => resolve(false), 3000);
      video.requestVideoFrameCallback(() => {
        clearTimeout(deadline);
        resolve(true);
      });
    }));
    assert.ok(presented, `no video frame submitted for the ${state} screenshot`);
  }
  await page.screenshot({ path: path.join(directory, `${state}.png`), animations: 'disabled' });
  if (checkCallLayout) {
    const { minimum, samples } = await contrast(page, state);
    console.log(`rtc_ui_contrast state=${state} minimum=${minimum.toFixed(2)} samples=${samples}`);
  }
}

async function verifyCompactCall(page) {
  const region = page.getByRole('region', { name: '通话控制' });
  const collapse = region.getByRole('button', { name: '收起通话' });
  const expand = region.getByRole('button', { name: '展开通话' });
  const navigation = page.getByRole('navigation', { name: '主导航' });
  const authority = () => page.evaluate(async () => {
    const active = await window.syncwave.chat.request({ method: 'GET', path: '/v1/calls/active' });
    const view = active.data?.items.find(call => call.my_seat.on_this_device);
    return { callId: view?.call_id, generation: view?.room_generation, peers: window.rtcMediaProof.connections.length };
  });
  const before = await authority();
  const inbound = await inboundAudioSamples(page);
  assert.ok(before.callId && before.generation && before.peers && inbound.length);
  await collapse.focus();
  await collapse.press('Enter');
  assert.equal(await region.getAttribute('data-rtc-layout'), 'compact');
  assert.equal(await expand.evaluate(button => button === document.activeElement), true);
  await region.getByRole('button', { name: '离开通话' }).waitFor();
  await navigation.getByRole('button', { name: '通讯录' }).click();
  await page.getByRole('heading', { name: '联系人', exact: true }).waitFor();
  await waitForAudio(page);
  const after = await inboundAudioSamples(page);
  assert.deepEqual(after.map(track => track.id), inbound.map(track => track.id));
  assert.ok(after.every((track, index) => track.samples > inbound[index].samples), 'audio must continue while the workspace is visible');
  assert.deepEqual(await authority(), before);
  await captureCallSurface(page, 'compact-contacts-audio');
  await expand.focus();
  await expand.press('Enter');
  assert.equal(await region.getAttribute('data-rtc-layout'), 'expanded');
  assert.equal(await collapse.evaluate(button => button === document.activeElement), true);
  assert.deepEqual(await authority(), before);
  console.log('rtc_ui_compact=keyboard_focus,contacts,same_authority_generation_and_peer,audio_rtp_continues');
}

async function verifyVideoLayout({ app, page }) {
  const region = page.getByRole('region', { name: '通话控制' });
  const leave = region.getByRole('button', { name: '离开通话' });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  for (const [width, height] of [[960, 640], [1440, 900], [390, 700]]) {
    await app.evaluate(({ BrowserWindow }, [width, height]) => {
      const window = BrowserWindow.getAllWindows()[0];
      if (width < 960) window.setMinimumSize(0, 0);
      window.setContentSize(width, height);
    }, [width, height]);
    await page.waitForFunction(([width, height]) => innerWidth === width && innerHeight === height, [width, height]);
    const bounds = await region.evaluate(element => ({
      document: document.documentElement.scrollWidth,
      region: element.scrollWidth,
      regionWidth: element.clientWidth,
      reducedMotion: matchMedia('(prefers-reduced-motion: reduce)').matches,
    }));
    assert.equal(bounds.document, width);
    assert.equal(bounds.region, bounds.regionWidth);
    assert.ok(bounds.reducedMotion);
    const button = await leave.boundingBox();
    assert.ok(button.width >= 44 && button.height >= 44 && button.x >= 0 && button.y + button.height <= height);
    const track = region.locator('video[data-rtc-remote-video]').first();
    await track.waitFor({ state: 'visible' });
    await captureCallSurface(page, `video-${width}x${height}`);
  }
  await app.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows()[0];
    window.setContentSize(1280, 800);
    window.setMinimumSize(960, 640);
  });
  await page.emulateMedia({ reducedMotion: null });
  console.log('rtc_ui_video_layout=960x640,1440x900,390x700_renderer,no_horizontal_scroll,visible_44px_hangup,reduced_motion');
}

async function verifyTurnListener(directory, port = 443) {
  const ca = await readFile(path.join(directory, 'root.pem'));
  function connect(servername) {
    return new Promise((resolve, reject) => {
      const socket = tls.connect({ host: '127.0.0.1', port, servername, ca, minVersion: 'TLSv1.2' });
      socket.once('error', reject);
      socket.setTimeout(4000, () => socket.destroy(new Error('TURN TLS handshake timed out')));
      socket.once('secureConnect', () => {
        const result = { protocol: socket.getProtocol(), authorized: socket.authorized };
        socket.end();
        resolve(result);
      });
    });
  }
  const handshake = await connect(turnDomain);
  assert.equal(handshake.authorized, true);
  await assert.rejects(connect('wrong.syncwave.test'), { code: 'ERR_TLS_CERT_ALTNAME_INVALID' });
  console.log(`rtc_turn_listener=${JSON.stringify({ ...handshake, wrongNameRejected: true })}`);
}

async function fixtureFile(exchange, name) {
  const until = Date.now() + 200_000;
  while (Date.now() < until) {
    try { return await readFile(path.join(exchange, name), 'utf8'); }
    catch (error) { if (error.code !== 'ENOENT') throw error; }
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(`Isolated media fixture did not provide ${name}`);
}

const signalPaths = new Set(['/rtc', '/rtc/v1', '/rtc/validate', '/rtc/v1/validate']);

async function signalRelay(exchange, t, originFile = 'desktop-signal-origin.txt') {
  const cert = await readFile(path.join(exchange, 'rtc-cert.pem'));
  const key = await readFile(path.join(exchange, 'rtc-key.pem'));
  const pin = createHash('sha256').update(new X509Certificate(cert).publicKey.export({ type: 'spki', format: 'der' })).digest('base64');
  const sockets = new Set();
  let target;
  function upstream(request) {
    if (!target || !signalPaths.has(new URL(request.url, 'http://127.0.0.1').pathname)) return null;
    return http.request({ hostname: '127.0.0.1', port: target.port,
      method: request.method, path: request.url, headers: request.headers });
  }
  const server = https.createServer({ cert, key }, (request, response) => {
    const next = upstream(request);
    if (!next) { response.writeHead(404).end(); return; }
    next.on('error', error => { console.log('rtc_signal_relay_http_error=' + error.code); response.destroy(); });
    next.on('response', reply => { console.log('rtc_signal_relay_http=' + reply.statusCode); response.writeHead(reply.statusCode, reply.headers); reply.pipe(response); });
    request.pipe(next);
  });
  server.on('connection', socket => {
    sockets.add(socket);
    socket.once('close', () => sockets.delete(socket));
  });
  server.on('upgrade', (request, socket, head) => {
    const next = upstream(request);
    if (!next) {
      console.log('rtc_signal_relay_ws_status=404');
      socket.end('HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n');
      return;
    }
    next.on('error', error => { console.log('rtc_signal_relay_ws_error=' + error.code); socket.destroy(); });
    next.on('response', reply => {
      console.log('rtc_signal_relay_ws_status=' + reply.statusCode);
      socket.end(`HTTP/1.1 ${reply.statusCode} ${reply.statusMessage}\r\nConnection: close\r\n\r\n`);
      reply.resume();
    });
    next.on('upgrade', (reply, remote, incoming) => {
      console.log('rtc_signal_relay_ws_status=' + reply.statusCode);
      const headers = [];
      for (let i = 0; i < reply.rawHeaders.length; i += 2) headers.push(`${reply.rawHeaders[i]}: ${reply.rawHeaders[i + 1]}`);
      socket.write(`HTTP/1.1 101 Switching Protocols\r\n${headers.join('\r\n')}\r\n\r\n`);
      if (incoming.length) socket.write(incoming);
      if (head.length) remote.write(head);
      socket.pipe(remote).pipe(socket);
      socket.on('error', () => remote.destroy());
      remote.on('error', () => socket.destroy());
      socket.on('close', () => remote.destroy());
      remote.on('close', () => socket.destroy());
    });
    next.end();
  });
  server.on('tlsClientError', error => {
    const code = typeof error.code === 'string' && /^E[A-Z0-9_]+$/.test(error.code) ? error.code : 'TLS_ERROR';
    console.log(`rtc_signal_relay_tls_error=${code}`);
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  t.after(() => {
    for (const socket of sockets) socket.destroy();
    return new Promise(resolve => server.close(resolve));
  });
  const origin = `wss://127.0.0.1:${server.address().port}`;
  await writeFile(path.join(exchange, originFile), origin);
  return { origin, pin, setTarget(value) { target = value; } };
}

async function loopbackFaultLink(t, sourcePort, targetPort) {
  let port = sourcePort;
  const sockets = new Set();
  const server = createServer(incoming => {
    const outgoing = createConnection({ host: '127.0.0.1', port: targetPort });
    for (const socket of [incoming, outgoing]) {
      sockets.add(socket);
      socket.once('close', () => sockets.delete(socket));
    }
    incoming.on('error', () => outgoing.destroy());
    outgoing.on('error', () => incoming.destroy());
    incoming.once('close', () => outgoing.destroy());
    outgoing.once('close', () => incoming.destroy());
    incoming.pipe(outgoing).pipe(incoming);
  });
  const open = () => new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => {
      server.off('error', reject);
      port = server.address().port;
      resolve();
    });
  });
  const cut = () => new Promise((resolve, reject) => {
    if (!server.listening) return resolve();
    server.close(error => error ? reject(error) : resolve());
    for (const socket of sockets) socket.destroy();
  });
  await open();
  t.after(cut);
  return { bind: `127.0.0.1:${port}`, cut, open };
}

async function providerFaultLinks(t, collaboration, observationBind) {
  const authority = new URL(collaboration);
  const observer = new URL(`http://${observationBind}`);
  assert.equal(authority.hostname, '127.0.0.1');
  assert.equal(observer.hostname, '127.0.0.1');
  const backend = createServer();
  await new Promise((resolve, reject) => {
    backend.once('error', reject);
    backend.listen(0, '127.0.0.1', resolve);
  });
  const observationPort = backend.address().port;
  await new Promise(resolve => backend.close(resolve));
  const links = await Promise.all([
    loopbackFaultLink(t, 0, Number(authority.port)),
    loopbackFaultLink(t, Number(observer.port), observationPort),
  ]);
  return {
    authority: `http://${links[0].bind}`,
    observationBind: `127.0.0.1:${observationPort}`,
    cut: () => Promise.all(links.map(link => link.cut())),
    open: () => Promise.all(links.map(link => link.open())),
  };
}

async function windowsProvider(t, exchange, collaboration, credentials, externalTurn, useRust = rustDesktopSfu) {
  const tcp = createServer();
  const udp = createSocket('udp4');
  await Promise.all([
    new Promise((resolve, reject) => { tcp.once('error', reject); tcp.listen(0, '127.0.0.1', resolve); }),
    new Promise((resolve, reject) => { udp.once('error', reject); udp.bind(0, '127.0.0.1', resolve); }),
  ]);
  const port = tcp.address().port;
  const udpPort = udp.address().port;
  await Promise.all([new Promise(resolve => tcp.close(resolve)), new Promise(resolve => udp.close(resolve))]);
  const configuration = {
    port, bind_addresses: ['127.0.0.1'],
    rtc: { udp_port: udpPort, tcp_port: 0, node_ip: '127.0.0.1', enable_loopback_candidate: true,
      use_external_ip: false, ips: { includes: ['127.0.0.1/32'] } },
    keys: { [credentials.mediaKey]: credentials.mediaSecret, [credentials.callbackKey]: credentials.callbackSecret },
    webhook: { api_key: credentials.callbackKey, urls: [`${collaboration}/internal/v1/rtc/media-events`],
      filter_params: { include_events: ['participant_joined', 'participant_left', 'participant_connection_aborted'] } },
  };
  if (turnMode) {
    const directory = process.env.SYNCWAVE_RTC_TURN_CERTIFICATE_DIRECTORY;
    configuration.turn = {
      enabled: true, domain: turnDomain, tls_port: 443, udp_port: 0,
      bind_addresses: ['127.0.0.1'], allow_restricted_peer_cidrs: ['127.0.0.1/32'],
      cert_file: path.join(directory, 'turn.pem'), key_file: path.join(directory, 'turn-key.pem'),
    };
  }
  if (externalTurn && !externalTurn.url) {
    configuration.rtc.turn_servers = (externalTurn.ports ?? [externalTurn.port]).map(port => ({
      host: '127.0.0.1', port, protocol: 'udp',
      username: 'syncwave-r0', credential: externalTurn.password,
    }));
  }
  const debugMedia = healthyDirect || Boolean(turnMode) || process.env.SYNCWAVE_RTC_DESKTOP_GROUP === 'true' || process.env.SYNCWAVE_RTC_DESKTOP_VIDEO === 'true';
  let observedDirectDelay = false;
  let directDelayError = false;
  const egress = new Map();
  const faultLinks = failoverPartition ? await providerFaultLinks(t, collaboration, credentials.observeBind) : null;
  if (debugMedia) configuration.logging = { level: 'debug' };
  const rustEnvironment = {
    SYNCWAVE_SFU_BIND: `127.0.0.1:${port}`,
    SYNCWAVE_SFU_MEDIA_IP: '127.0.0.1',
    SYNCWAVE_RTC_LIVEKIT_API_KEY: credentials.mediaKey,
    SYNCWAVE_RTC_LIVEKIT_API_SECRET: credentials.mediaSecret,
    SYNCWAVE_SFU_WEBHOOK_API_KEY: credentials.callbackKey,
    SYNCWAVE_SFU_WEBHOOK_API_SECRET: credentials.callbackSecret,
    ...(externalTurn?.url ? { SYNCWAVE_SFU_TURN_URLS: externalTurn.url, SYNCWAVE_SFU_TURN_SHARED_SECRET: externalTurn.password } : {}),
    ...(faultLinks ? { SYNCWAVE_SFU_TRACE_EGRESS: '1' } : {}),
  };
  const processHandle = spawn(path.join(exchange, useRust ? 'syncwave-sfu.exe' : 'rtc-livekit-protected.exe'), [], {
    windowsHide: true, stdio: debugMedia ? ['ignore', 'pipe', 'pipe'] : 'ignore', cwd: exchange,
    env: { ...process.env, ...(useRust ? rustEnvironment : { LIVEKIT_CONFIG: JSON.stringify(configuration) }),
      SYNCWAVE_RTC_AUTHORITY_URL: faultLinks?.authority ?? collaboration, SYNCWAVE_RTC_AUTHORITY_TOKEN: credentials.nodeToken,
      ...(credentials.observeBind ? { SYNCWAVE_RTC_OBSERVATION_BIND: faultLinks?.observationBind ?? credentials.observeBind,
        SYNCWAVE_RTC_OBSERVATION_TOKEN: credentials.observeToken } : {}),
    },
  });
  if (debugMedia) {
    for (const stream of [processHandle.stdout, processHandle.stderr]) {
      createInterface({ input: stream }).on('line', line => {
        if (healthyDirect && line === `SYNCWAVE_RTC_DIRECT_DELAY port=${udpPort} ingress_ms=33`) observedDirectDelay = true;
        if (healthyDirect && line.startsWith('SYNCWAVE_RTC_DIRECT_DELAY_ERROR ')) directDelayError = true;
        if (line.startsWith('SYNCWAVE_RTC_DIRECT_DELAY')) console.log(line);
        const sent = /^SYNCWAVE_SFU_EGRESS_CLOSED port=(\d+) last_rtp_ms=(\d+)$/.exec(line);
        if (sent) {
          egress.set(Number(sent[1]), Number(sent[2]));
          console.log(line);
        }
        if (/starting TURN server|track (?:un)?published|media track received|syncwave visual publication (?:denied|retired)|dropping media|can't find MediaTrack|could not get mid for track|stream allocation|streamed tracks changed|subscribed to track/i.test(line)) {
          console.log(`rtc_sfu_media ${line}`);
        }
      });
    }
  }
  let failure;
  const closed = new Promise(resolve => processHandle.once('close', resolve));
  processHandle.once('error', error => { failure = error.code; });
  t.after(async () => {
    if (processHandle.exitCode === null && processHandle.signalCode === null && !failure) processHandle.kill();
    await closed;
  });
  const target = new URL(`http://127.0.0.1:${port}`);
  for (let attempt = 0; attempt < 80; attempt += 1) {
    if (failure || processHandle.exitCode !== null || processHandle.signalCode !== null) {
      throw new Error(`Protected candidate failed to start (${failure ?? processHandle.exitCode ?? processHandle.signalCode})`);
    }
    let ready = false;
    try {
      const response = await fetch(useRust ? new URL('/rtc/validate', target) : target,
        { signal: AbortSignal.timeout(200) });
      ready = useRust ? response.status === 401 : response.ok;
    } catch { /* Wait for the isolated provider to listen. */ }
    if (ready && (!healthyDirect || observedDirectDelay)) {
      if (turnMode) await verifyTurnListener(process.env.SYNCWAVE_RTC_TURN_CERTIFICATE_DIRECTORY, externalTurn?.url ? externalTurn.port : 443);
      return { target, udpPort, processHandle, useRust, egress, faultLinks, hasDirectDelayError: () => directDelayError,
        observation: useRust ? { bind: credentials.observeBind, token: credentials.observeToken } : undefined };
    }
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error('Protected Windows media node did not start');
}

async function desktop(t, executablePath, exchange, login, label, { endpoints, origin, pin, externalTurn }) {
  const env = { ...process.env,
    SYNCWAVE_IDENTITY_ENDPOINT: endpoints.identity,
    SYNCWAVE_COLLABORATION_ENDPOINT: endpoints.collaboration,
    SYNCWAVE_REALTIME_ENDPOINT: endpoints.realtime,
    SYNCWAVE_RTC_SIGNAL_ORIGINS: origin,
  };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  const deviceSwitch = process.env.SYNCWAVE_RTC_DESKTOP_DEVICE_SWITCH === 'true';
  const physicalAudio = process.env.SYNCWAVE_RTC_DESKTOP_PHYSICAL_AUDIO === 'true';
  const cameraFile = !physicalAudio && !deviceSwitch ? path.join(exchange, 'fixture-camera.y4m') : null;
  const fakeDevices = deviceSwitch ? '=device-count=4' : '';
  const relayUdpPort = externalTurn?.ports?.[label === 'caller' ? 0 : 1] ?? externalTurn?.port;
  const profile = path.join(exchange, `profile-${label}`);
  const certificatePins = [pin];
  if (rustTurnPinnedLeaf) {
    assert.ok(rustDesktopSfu && turnMode === 'turn-tls' && externalTurn?.url, 'the leaf pin belongs to the isolated TLS relay');
    const leafFile = path.join(process.env.SYNCWAVE_RTC_TURN_CERTIFICATE_DIRECTORY, 'turn.pem');
    const certificate = new X509Certificate(await readFile(leafFile));
    certificatePins.push(createHash('sha256').update(certificate.publicKey.export({ type: 'spki', format: 'der' })).digest('base64'));
    console.log(`rtc_desktop_turn_leaf_pin=${label}`);
  }
  const app = await electron.launch({ executablePath, env, timeout: 30000, args: [
    `--user-data-dir=${profile}`,
    `--ignore-certificate-errors-spki-list=${certificatePins.join(',')}`,
    ...(turnMode ? [`--host-resolver-rules=MAP ${turnDomain} 127.0.0.1`, '--no-proxy-server'] : []),
    ...(externalTurn || healthyDirect || rustDesktopSfu || engineRollback ? ['--allow-loopback-in-peer-connection'] : []),
    ...(physicalAudio ? [] : [`--use-fake-device-for-media-stream${fakeDevices}`]),
    ...(cameraFile ? [`--use-file-for-fake-video-capture=${cameraFile}`] : []),
  ] });
  t.after(async () => {
    await app.close().catch(() => {});
    if (externalTurn?.url) {
      const directory = await realpath(exchange);
      const ownedProfile = await realpath(profile);
      assert.ok(path.basename(directory).startsWith('syncwave-rtc-group-exchange-') &&
        path.dirname(ownedProfile) === directory && path.basename(ownedProfile) === `profile-${label}`);
      await rm(ownedProfile, { recursive: true, maxRetries: 4, retryDelay: 100 });
      console.log(`rtc_desktop_turn_profile_removed=${label}`);
    }
  });
  const page = await app.firstWindow();
  const readSetupTrace = weakTurnProbe || healthyDirect ? await startWeakTurnSetupTrace(app, page, origin) : null;
  page.on('requestfailed', request => {
    if (request.url().startsWith(origin.replace('wss:', 'https:'))) console.log(`rtc_desktop_signal_${label}=${request.failure()?.errorText}`);
  });
  if (turnMode) {
    page.on('websocket', socket => {
      if (socket.url().startsWith(origin + '/')) {
        socket.on('socketerror', message => console.log(`rtc_turn_signaling=${label} ${message.match(/ERR_[A-Z_]+/)?.[0] ?? 'socket_error'}`));
      }
    });
    const signalProbe = await chromiumTlsProbe(app, origin.replace('wss:', 'https:') + '/rtc/validate');
    console.log(`rtc_turn_signaling_probe=${label} ${signalProbe}`);
    assert.equal(signalProbe, 'HTTP 401', 'the existing test WSS endpoint reaches the media authority');
  }
  await page.getByLabel('用户名', { exact: true }).fill(login);
  await page.getByLabel('密码', { exact: true }).fill('RTC lease integration fixture password');
  await page.getByRole('button', { name: '登录', exact: true }).click();
  await page.getByRole('navigation', { name: '主导航' }).waitFor();
  await page.evaluate(({ onlyRelayUrl, traceSetup }) => {
    const Peer = window.RTCPeerConnection;
    const connections = [];
    const tracks = [];
    const captureEvents = [];
    const relayAttempts = [];
    const relayIceErrors = [];
    const setupTrace = [];
    const uiTrace = [];
    if (traceSetup) {
      const actions = new Map([['接听', 'answer'], ['开启麦克风', 'microphone'], ['开启摄像头', 'camera'],
        ['离开通话', 'leave'], ['发起语音通话', 'dial-audio'], ['发起视频通话', 'dial-video']]);
      document.addEventListener('click', event => {
        if (!event.isTrusted || !(event.target instanceof Element) || uiTrace.length >= 32) return;
        const button = event.target.closest('button');
        const action = actions.get(button?.getAttribute('aria-label') ?? button?.textContent?.trim());
        if (action) uiTrace.push({ action, at: Date.now(), visibility: document.visibilityState, focused: document.hasFocus() });
      }, true);
    }
    function restrictIce(configuration) {
      if (!onlyRelayUrl) return configuration;
      const offered = configuration?.iceServers ?? [];
      const iceServers = offered.flatMap(server => {
        const urls = [server.urls].flat().filter(url => url === onlyRelayUrl);
        return urls.length ? [{ ...server, urls }] : [];
      });
      relayAttempts.push({ offeredServers: offered.length, tlsServers: iceServers.length });
      if (offered.length && !iceServers.length) throw new Error('SFU did not issue the fixture TURN URL');
      return { ...configuration, iceServers, iceTransportPolicy: 'relay' };
    }
    window.RTCPeerConnection = class extends Peer {
      constructor(configuration) {
        const started = traceSetup ? Date.now() : 0;
        super(restrictIce(configuration));
        const peer = connections.length;
        connections.push(this);
        if (traceSetup) {
          const record = (event, state, at = Date.now()) => {
            if (setupTrace.length < 160) setupTrace.push({ peer, event, state, at });
          };
          record('constructor-entered', 'new', started);
          record('created', this.connectionState);
          this.addEventListener('icegatheringstatechange', () => record('gathering', this.iceGatheringState));
          this.addEventListener('iceconnectionstatechange', () => record('ice', this.iceConnectionState));
          this.addEventListener('connectionstatechange', () => record('connection', this.connectionState));
          this.addEventListener('icecandidate', ({ candidate }) => record('candidate', candidate?.type ?? 'complete'));
          this.addEventListener('track', ({ track }) => record('track', track.kind));
        }
        if (onlyRelayUrl) {
          this.addEventListener('icecandidateerror', event => {
            if (event.url === onlyRelayUrl) relayIceErrors.push(event.errorCode);
          });
        }
      }
      setConfiguration(configuration) {
        super.setConfiguration(restrictIce(configuration));
      }
    };
    const capture = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (...args) => {
      const recordCapture = (event, code) => {
        if (!traceSetup || captureEvents.length >= 96) return;
        const constraints = args[0];
        captureEvents.push({ event, audio: Boolean(constraints?.audio), video: Boolean(constraints?.video), at: Date.now(), code });
      };
      recordCapture('capture-requested');
      let stream;
      try {
        stream = await capture(...args);
        recordCapture('capture-granted');
      } catch (error) {
        recordCapture('capture-rejected', error instanceof DOMException ? error.name : 'Error');
        throw error;
      }
      tracks.push(...stream.getTracks());
      for (const track of stream.getTracks()) {
        track.addEventListener('ended', () => captureEvents.push({ kind: track.kind, event: 'source-ended' }), { once: true });
        const stop = track.stop.bind(track);
        track.stop = () => {
          captureEvents.push({ kind: track.kind, event: 'stop-called', stack: new Error().stack?.split('\n').slice(1, 4) });
          stop();
        };
      }
      return stream;
    };
    const displayTracks = [];
    const displayAttempts = [];
    const captureDisplay = navigator.mediaDevices.getDisplayMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getDisplayMedia = async (...args) => {
      const attempt = { focused: document.hasFocus(), active: navigator.userActivation.isActive };
      displayAttempts.push(attempt);
      try {
        const stream = await captureDisplay(...args);
        displayTracks.push(...stream.getTracks());
        return stream;
      } catch (error) {
        attempt.error = error.name;
        attempt.message = error.message;
        throw error;
      }
    };
    window.rtcMediaProof = { connections, tracks, displayTracks, displayAttempts, captureEvents, relayAttempts, relayIceErrors, setupTrace, uiTrace };
  }, { onlyRelayUrl: turnMode ? (externalTurn?.url ?? turnUrl) : relayUdpPort ? `turn:127.0.0.1:${relayUdpPort}?transport=udp` : null,
    traceSetup: Boolean(readSetupTrace) });
  const blocked = await page.evaluate(() => new Promise(resolve => {
    const deadline = setTimeout(() => resolve(false), 2000);
    window.addEventListener('securitypolicyviolation', event => {
      if (event.effectiveDirective === 'connect-src' && event.blockedURI.startsWith('https://127.0.0.1:9')) {
        clearTimeout(deadline);
        resolve(true);
      }
    });
    void fetch('https://127.0.0.1:9/').catch(() => {});
  }));
  assert.equal(blocked, true, 'Main blocks destinations outside the configured media origin');
  if (process.env.SYNCWAVE_RTC_DESKTOP_DEVICE_SWITCH === 'true') {
    page.on('console', message => {
      const content = message.text();
      if (/^(publishing track|unpublishing track|track ended|could not restart track|could not restart camera)/i.test(content)) {
        console.log(`rtc_browser_media=${label} ${content.split('\n')[0].split(' {')[0]}`);
      }
    });
  }
  return { app, page, readSetupTrace };
}

async function assertDenied(page, constraints) {
  const denied = await page.evaluate(async input => {
    try {
      const stream = await navigator.mediaDevices.getUserMedia(input);
      stream.getTracks().forEach(track => track.stop());
      return false;
    } catch (error) { return error.name === 'NotAllowedError'; }
  }, constraints);
  assert.equal(denied, true);
}

async function waitForAudio(page) {
  await page.waitForFunction(async forceRelay => {
    const playing = [...document.querySelectorAll('audio[data-rtc-remote-audio]')]
      .some(element => !element.paused && element.currentTime > 0.15);
    if (!playing) return false;
    let decoded = false;
    let requiredPath = false;
    for (const connection of window.rtcMediaProof.connections) {
      if (connection.connectionState !== 'connected') continue;
      const stats = await connection.getStats();
      for (const stat of stats.values()) {
        if (stat.type === 'inbound-rtp' && stat.kind === 'audio' && stat.totalAudioEnergy > 0 && stat.totalSamplesReceived > 0) decoded = true;
        if (stat.type === 'transport' && stat.selectedCandidatePairId) {
          const pair = stats.get(stat.selectedCandidatePairId);
          const candidate = stats.get(pair?.localCandidateId);
          if (forceRelay ? candidate?.candidateType === 'relay' && candidate.relayProtocol === 'tls' : candidate?.protocol === 'udp') {
            requiredPath = true;
          }
        }
      }
    }
    return decoded && requiredPath;
  }, Boolean(turnMode), { timeout: 12000 });
}

async function inboundAudioSamples(page) {
  return page.evaluate(async () => {
    const result = [];
    for (const peer of window.rtcMediaProof.connections) {
      if (peer.connectionState !== 'connected') continue;
      for (const stat of (await peer.getStats()).values()) {
        if (stat.type === 'inbound-rtp' && stat.kind === 'audio' && stat.totalSamplesReceived > 0) {
          result.push({ id: stat.id, samples: stat.totalSamplesReceived });
        }
      }
    }
    return result.sort((a, b) => a.id.localeCompare(b.id));
  });
}

async function verifyDependencyRestart(exchange, pages, dependency) {
  await Promise.all(pages.map(waitForAudio));
  await fixtureFile(exchange, 'desktop-dependency-ready');
  await writeFile(path.join(exchange, 'desktop-dependency-restart'), 'begin');
  await fixtureFile(exchange, 'desktop-dependency-down');
  const baseline = await Promise.all(pages.map(inboundAudioSamples));
  assert.ok(baseline.every(receivers => receivers.length > 0));
  let previous = baseline;
  const intervals = [];
  for (let second = 0; second < 4; second += 1) {
    await new Promise(resolve => setTimeout(resolve, 1000));
    const next = await Promise.all(pages.map(inboundAudioSamples));
    const delta = next.map((receivers, index) => {
      assert.deepEqual(receivers.map(stat => stat.id), previous[index].map(stat => stat.id));
      return receivers.map((stat, track) => stat.samples - previous[index][track].samples);
    });
    assert.ok(delta.flat().every(samples => samples > 0), `audio stopped during ${dependency} outage`);
    intervals.push(delta);
    previous = next;
  }
  console.log(`rtc_windows_dependency_outage_audio=${JSON.stringify({ dependency, intervals })}`);
  await writeFile(path.join(exchange, 'desktop-dependency-media-observed'), 'decoded');
  await fixtureFile(exchange, 'desktop-dependency-authority-recovered');
  await Promise.all(pages.map(waitForAudio));
  const restored = await Promise.all(pages.map(inboundAudioSamples));
  for (const [index, receivers] of restored.entries()) {
    assert.deepEqual(receivers.map(stat => stat.id), baseline[index].map(stat => stat.id));
    assert.ok(receivers.every((stat, track) => stat.samples > baseline[index][track].samples));
  }
  await writeFile(path.join(exchange, 'desktop-dependency-recovered'), 'decoded');
}

async function waitForVideo(page) {
  await page.waitForFunction(async () => {
    const rendered = [...document.querySelectorAll('video[data-rtc-remote-video]')]
      .some(element => !element.paused && element.videoWidth > 0 && element.currentTime > 0.1);
    if (!rendered) return false;
    for (const connection of window.rtcMediaProof.connections) {
      if (connection.connectionState !== 'connected') continue;
      if ([...(await connection.getStats()).values()].some(stat =>
        stat.type === 'inbound-rtp' && stat.kind === 'video' && stat.framesDecoded > 2)) return true;
    }
    return false;
  }, null, { timeout: 12000 });
}

function chromiumTlsProbe(app, url) {
  return app.evaluate(({ net }, target) => new Promise(resolve => {
    const request = net.request(target);
    const timer = setTimeout(() => {
      request.abort();
      resolve('timeout');
    }, 4000);
    request.once('error', error => {
      clearTimeout(timer);
      resolve(error.message);
    });
    request.once('response', response => {
      clearTimeout(timer);
      response.resume();
      resolve(`HTTP ${response.statusCode}`);
    });
    request.end();
  }), url);
}

async function assertUntrustedTurnCertificate(app, label, port) {
  const result = await chromiumTlsProbe(app, `https://${turnDomain}:${port}/`);
  console.log(`rtc_turn_chromium_certificate=${label} ${result}`);
  assert.equal(result, 'net::ERR_CERT_AUTHORITY_INVALID');
}

async function assertSelectedTurnPath(page, label) {
  const selected = await page.evaluate(async () => {
    const pairs = [];
    for (const peer of window.rtcMediaProof.connections) {
      if (peer.connectionState !== 'connected') continue;
      const stats = await peer.getStats();
      for (const transport of stats.values()) {
        if (transport.type !== 'transport' || !transport.selectedCandidatePairId) continue;
        const pair = stats.get(transport.selectedCandidatePairId);
        const local = stats.get(pair?.localCandidateId);
        if (!local) continue;
        pairs.push({ candidate: local.candidateType, relayProtocol: local.relayProtocol, bytesReceived: pair.bytesReceived });
      }
    }
    return pairs;
  });
  console.log(`rtc_turn_selected_path=${label} ${JSON.stringify(selected)}`);
  assert.ok(selected.some(pair => pair.bytesReceived > 0), 'a selected candidate pair received real traffic');
  assert.ok(selected.every(pair => pair.candidate === 'relay' && pair.relayProtocol === 'tls'),
    'all selected desktop media paths use TURN/TLS');
}

async function verifyUntrustedTurn(callerApp, calleeApp, exchange, port = 443) {
  for (const [label, desktopApp] of [['caller', callerApp], ['callee', calleeApp]]) {
    await assertUntrustedTurnCertificate(desktopApp.app, label, port);
    await desktopApp.page.waitForFunction(() => {
      const proof = window.rtcMediaProof;
      return proof.relayIceErrors.length > 0 || proof.connections.some(peer =>
        ['closed', 'failed', 'connected'].includes(peer.connectionState));
    }, null, { timeout: 16000 });
    const observed = await desktopApp.page.evaluate(() => {
      const proof = window.rtcMediaProof;
      return {
        peers: proof.connections.length,
        connected: proof.connections.some(peer => peer.connectionState === 'connected'),
        capture: proof.tracks.length,
        attempts: proof.relayAttempts, errors: proof.relayIceErrors,
      };
    });
    console.log(`rtc_turn_browser_attempt=${label} ${JSON.stringify(observed)}`);
    assert.ok(observed.peers > 0, 'a real peer connection attempted to connect');
    assert.ok(observed.attempts.some(attempt => attempt.tlsServers > 0), 'the SFU issued a credential for the real TURN endpoint');
    assert.deepEqual({ connected: observed.connected, capture: observed.capture }, { connected: false, capture: 0 });
  }
  if (checkCallLayout) {
    await Promise.all([['caller', callerApp.page], ['callee', calleeApp.page]].map(async ([side, page]) => {
      await page.getByRole('status').filter({ hasText: '媒体连接已中断' }).waitFor({ timeout: 22000 });
      await captureCallSurface(page, `untrusted-turn-${side}`);
    }));
  }
  for (const page of [callerApp.page, calleeApp.page]) {
    await page.getByRole('region', { name: '通话控制' }).waitFor({ state: 'hidden', timeout: 25000 });
  }
  await writeFile(path.join(exchange, 'desktop-turn-untrusted-ended'), 'yes');
  console.log('rtc_windows_turn_untrusted=relay_only,certificate_rejected,media_never_connected');
}

async function verifySharedWindow(app, caller, callee) {
  const title = 'Syncwave RTC fixture source';
  await app.evaluate(async ({ BrowserWindow }, title) => {
    const source = new BrowserWindow({ width: 400, height: 300, title, show: false,
      webPreferences: { partition: 'rtc-evidence-source', sandbox: true, contextIsolation: true, nodeIntegration: false } });
    globalThis.rtcEvidenceSource = source;
    const html = `<title>${title}</title><body style="margin:0;background:rgb(10,210,30)"></body>`;
    await source.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(html));
    source.showInactive();
    BrowserWindow.getAllWindows().find(window => window !== source)?.focus();
  }, title);
  const forged = await caller.evaluate(async () => {
    const calls = await window.syncwave.chat.request({method:'GET',path:'/v1/calls/active'});
    const call = calls.data.items.find(view => view.my_seat.on_this_device);
    return window.syncwave.rtc.prepareDisplay(call.call_id, 'window:nonexistent');
  });
  assert.equal(forged, false);
  const share = caller.getByRole('button', { name: '共享屏幕', exact: true });
  const chooser = caller.getByRole('dialog', { name: '选择共享来源', exact: true });
  await share.click();
  if (checkCallLayout) {
    await chooser.getByRole('button', { name: title, exact: true }).waitFor();
    await captureCallSurface(caller, 'share-chooser');
    await caller.keyboard.press('Escape');
    await chooser.waitFor({ state: 'hidden' });
    await share.evaluate(button => {
      if (button !== document.activeElement) throw new Error('Share chooser did not restore trigger focus');
    });
    await share.press('Enter');
  }
  await chooser.getByRole('button', { name: title, exact: true }).click();
  try {
    await caller.getByRole('button', { name: '停止共享', exact: true }).waitFor({ timeout: 12000 });
  } catch (error) {
    const diagnostics = await caller.evaluate(() => ({ display: window.rtcMediaProof.displayAttempts,
      status: document.querySelector('section[aria-label="通话控制"] [role="alert"]')?.textContent }));
    console.log(`rtc_display_attempt=${JSON.stringify(diagnostics)}`);
    throw error;
  }
  const remote = callee.locator('video[data-rtc-source="screen_share"]');
  await remote.waitFor({ timeout: 12000 });
  await callee.waitForFunction(() => {
    const video = document.querySelector('video[data-rtc-source="screen_share"]');
    if (!video || video.paused || video.videoWidth < 100 || video.currentTime < 0.1) return false;
    const canvas = document.createElement('canvas');
    canvas.width = 8;
    canvas.height = 8;
    const context = canvas.getContext('2d');
    context.drawImage(video, 0, 0, 8, 8);
    const pixel = context.getImageData(4, 4, 1, 1).data;
    return pixel[1] > 140 && pixel[0] < 80 && pixel[2] < 90;
  }, null, { timeout: 12000 });
  await captureCallSurface(callee, 'shared-window');
  await caller.getByRole('button', { name: '停止共享', exact: true }).click();
  await remote.waitFor({ state: 'hidden' });
  await caller.waitForFunction(() => window.rtcMediaProof.displayTracks.length > 0 &&
    window.rtcMediaProof.displayTracks.every(track => track.readyState === 'ended'));
  await waitForVideo(callee);
  console.log('rtc_windows_share=real_selected_window,far_end_content_matched,unpublish_cleanup,camera_continued');
}

async function verifyGroupCall(host, member, guest, fixture, exchange) {
  const hostPage = host.page;
  const memberPage = member.page;
  const guestPage = guest.page;
  const button = (page, name) => page.getByRole('button', { name, exact: true });
  const controls = page => page.getByRole('region', { name: '通话控制' });
  const showRoster = page => button(page, '通话成员').click();
  const inviteGuest = async () => {
    await showRoster(hostPage);
    await button(hostPage, '邀请群成员').click();
    await button(hostPage, fixture.guest).click();
    await button(hostPage, '发出邀请').click();
    await hostPage.getByRole('heading', { name: '通话成员', exact: true }).waitFor();
    await button(hostPage, '关闭').click();
  };
  const publish = async page => {
    await button(page, '开启麦克风').click();
    await button(page, '关闭麦克风').waitFor();
    await button(page, '开启摄像头').click();
    await button(page, '关闭摄像头').waitFor();
  };
  const observe = async (page, peers) => {
    try {
      await Promise.all([waitForAudio(page), waitForVideo(page)]);
      await page.waitForFunction(expected => {
        const playing = selector => [...document.querySelectorAll(selector)]
          .filter(media => !media.paused && media.currentTime > 0.15).length;
        return playing('audio[data-rtc-remote-audio]') === expected &&
          playing('video[data-rtc-remote-video]') === expected;
      }, peers, { timeout: 12_000 });
    } catch (error) {
      const observation = await page.evaluate(async () => ({
        controls: document.querySelector('[aria-label="通话控制"]')?.textContent,
        elements: [...document.querySelectorAll('audio[data-rtc-remote-audio],video[data-rtc-remote-video]')]
          .map(media => ({
            type: media.tagName, paused: media.paused, currentTime: media.currentTime, width: media.videoWidth,
            bounds: media.getBoundingClientRect().toJSON(),
          })),
        localTracks: window.rtcMediaProof.tracks.map(track => ({ kind: track.kind, readyState: track.readyState })),
        captureEvents: window.rtcMediaProof.captureEvents,
        inbound: (await Promise.all(window.rtcMediaProof.connections.map(async peer => ({
          state: peer.connectionState,
          tracks: [...(await peer.getStats()).values()].filter(stat => ['inbound-rtp', 'outbound-rtp'].includes(stat.type))
            .map(stat => ({ type: stat.type, kind: stat.kind, packets: stat.packetsReceived ?? stat.packetsSent,
              frames: stat.framesDecoded ?? stat.framesEncoded })),
        })))),
      }));
      const role = page === hostPage ? 'host' : page === memberPage ? 'member' : 'guest';
      console.log(`rtc_group_media_failure=${role} expected=${peers} ${JSON.stringify(observation)}`);
      throw error;
    }
  };

  await hostPage.locator(`[data-room-id="${fixture.room}"] button`).first().click();
  await button(hostPage, '发起视频通话').click();
  await button(hostPage, fixture.callee).click();
  await button(hostPage, '开始通话').click();
  await button(memberPage, '接听').click();
  await Promise.all([hostPage, memberPage].map(publish));
  await Promise.all([hostPage, memberPage].map(page => observe(page, 1)));
  assert.equal(await button(guestPage, '接听').count(), 0, 'the uninvited group member has no incoming call');
  await showRoster(memberPage);
  await memberPage.getByRole('list', { name: '参与者' }).getByRole('listitem').first().waitFor();
  assert.equal(await button(memberPage, '邀请群成员').count(), 0);
  assert.equal(await button(memberPage, '移出通话').count(), 0);
  await button(memberPage, '关闭').click();

  await inviteGuest();
  await button(guestPage, '接听').click();
  await publish(guestPage);
  await Promise.all([hostPage, memberPage, guestPage].map(page => observe(page, 2)));
  await captureCallSurface(hostPage, 'group-video');
  await writeFile(path.join(exchange, 'desktop-group-connected'), 'yes');
  await fixtureFile(exchange, 'desktop-group-authority-connected');

  await showRoster(hostPage);
  const guestRow = hostPage.getByRole('listitem').filter({ hasText: fixture.guest });
  if (process.env.SYNCWAVE_RTC_UI_EVIDENCE) {
    await guestRow.waitFor();
    await captureCallSurface(hostPage, 'group-roster');
  }
  await button(guestRow, '移出通话').click();
  await guestRow.waitFor({ state: 'hidden' });
  await button(hostPage, '关闭').click();
  await controls(guestPage).waitFor({ state: 'hidden' });
  await guestPage.waitForFunction(() => window.rtcMediaProof.tracks.every(track => track.readyState === 'ended'));
  await Promise.all([hostPage, memberPage].map(page => observe(page, 1)));
  await writeFile(path.join(exchange, 'desktop-group-removed'), 'yes');
  await fixtureFile(exchange, 'desktop-group-authority-removed');

  await inviteGuest();
  await button(guestPage, '接听').click();
  await publish(guestPage);
  await Promise.all([hostPage, memberPage, guestPage].map(page => observe(page, 2)));
  await writeFile(path.join(exchange, 'desktop-group-rejoined'), 'yes');
  await fixtureFile(exchange, 'desktop-group-authority-rejoined');
  for (const page of [guestPage, memberPage, hostPage]) {
    await button(page, '离开通话').click();
    await controls(page).waitFor({ state: 'hidden' });
  }
  await writeFile(path.join(exchange, 'desktop-group-ended'), 'yes');
  console.log('rtc_windows_group=three_packed_apps,bidirectional_audio_video,late_invite,host_remove,others_continue,reinvite,new_media,cleanup');
}

async function writeFixtureCamera(exchange) {
  const width = 640;
  const height = 360;
  const pixels = width * height;
  const frames = [Buffer.from(`YUV4MPEG2 W${width} H${height} F24:1 Ip A1:1 C420\n`)];
  for (let number = 0; number < 48; number += 1) {
    const frame = Buffer.alloc(pixels * 3 / 2, 128);
    for (let x = 0; x < width; x += 1) {
      const y = 40 + (((x + number * 16) % width) > width / 2 ? 140 : 0);
      for (let row = 0; row < height; row += 1) frame[row * width + x] = y;
    }
    frames.push(Buffer.from('FRAME\n'), frame);
  }
  await writeFile(path.join(exchange, 'fixture-camera.y4m'), Buffer.concat(frames));
}

async function describeCameraControls(page, stage) {
  const state = await page.evaluate(() => {
    const controls = document.querySelector('[aria-label="通话控制"]');
    return {
      status: controls?.querySelector('[role="status"]')?.textContent,
      buttons: [...(controls?.querySelectorAll('button') ?? [])].map(button => ({
        label: button.textContent, pressed: button.getAttribute('aria-pressed'), disabled: button.disabled,
      })),
      dialogs: [...document.querySelectorAll('[role="dialog"]')].map(element => element.getAttribute('data-state')),
      ariaHidden: controls?.closest('[aria-hidden="true"]') !== null,
      focus: document.activeElement?.textContent?.slice(0, 25),
      senders: window.rtcMediaProof.connections.flatMap(peer => peer.getSenders())
        .filter(sender => sender.track?.kind === 'video').map(({ track }) => ({ state: track.readyState, enabled: track.enabled, muted: track.muted })),
      capture: window.rtcMediaProof.tracks.filter(track => track.kind === 'video')
        .map(track => ({ state: track.readyState, enabled: track.enabled, muted: track.muted })),
      remoteVideo: [...document.querySelectorAll('video[data-rtc-remote-video]')].map(video => ({
        sid: video.dataset.rtcTrackSid, source: video.dataset.rtcSource, width: video.videoWidth, time: video.currentTime,
      })),
      captureEvents: window.rtcMediaProof.captureEvents.slice(-6).map(({ kind, event }) => ({ kind, event })),
    };
  });
  console.log(`rtc_camera_controls=${stage} ${JSON.stringify(state)}`);
}

const remoteCameraSelector = 'video[data-rtc-remote-video][data-rtc-source="camera"]';

async function remoteCameraId(page) {
  return page.locator(remoteCameraSelector).getAttribute('data-rtc-track-sid', { timeout: 5000 });
}

async function waitForReplacementCamera(page, previousId) {
  await page.waitForFunction(({ selector, previousId }) => [...document.querySelectorAll(selector)].some(video => {
    const sid = video.dataset.rtcTrackSid;
    return sid && sid !== previousId && video.videoWidth > 0 && video.currentTime > 0.15;
  }), { selector: remoteCameraSelector, previousId }, { timeout: 12000 });
}

async function verifyCameraEndurance(exchange, desktops, links, sfuPort, cycles) {
  const pages = desktops.map(item => item.page);
  const buttons = (page, label) => page.getByRole('button', { name: label, exact: true });
  for (let cycle = 1; cycle <= cycles; cycle++) {
    await Promise.all(desktops.map(item => item.readSetupTrace.reset()));
    const started = Date.now();
    let stage = 'before-release';
    try {
      const previous = await Promise.all(pages.map(remoteCameraId));
      stage = 'release';
      await Promise.all(pages.map(page => buttons(page, '关闭摄像头').click({ timeout: 6000 })));
      await Promise.all(pages.map(page => page.waitForFunction(selector => !document.querySelector(selector) &&
        window.rtcMediaProof.tracks.filter(track => track.kind === 'video').every(track => track.readyState === 'ended'),
      remoteCameraSelector, { timeout: 7000 })));
      const released = Date.now();
      stage = 'publish';
      await Promise.all(pages.map(page => buttons(page, '开启摄像头').click({ timeout: 6000 })));
      stage = 'receive';
      const observed = await Promise.all(pages.map(async (page, index) => {
        await waitForReplacementCamera(page, previous[index]);
        const track = await waitForWeakTurnOutput(page, 'video', {
          sfuPort, turnUrl: `turn:127.0.0.1:${links[index].port}?transport=udp`,
        });
        return { at: Date.now(), frames: track.frames, rttMs: track.rttMs };
      }));
      await weakTurnObservation(exchange, { kind: 'camera-endurance', cycle, started, released, observed, status: 'passed' });
      await writeFile(path.join(exchange, `desktop-camera-endurance-${cycle}`), 'observed');
    } catch (error) {
      const setup = await Promise.allSettled(desktops.map(item => item.readSetupTrace.read()));
      const media = await Promise.allSettled(desktops.map(item => item.readSetupTrace.mediaState()));
      await weakTurnObservation(exchange, { kind: 'camera-endurance', cycle, started, stage, status: 'failed',
        setup: setup.map(result => result.status === 'fulfilled' ? result.value : null),
        media: media.map(result => result.status === 'fulfilled' ? result.value : null) });
      throw error;
    }
  }
  await fixtureFile(exchange, 'desktop-camera-endurance-authority-confirmed');
  console.log(`rtc_camera_endurance=cycles:${cycles},both_captures_released_and_republished`);
}

async function verifyCameraSwitch(owner, remote) {
  const originalRemoteTrack = await remoteCameraId(remote);
  assert.ok(originalRemoteTrack);
  await owner.waitForFunction(() => window.rtcMediaProof.connections.some(peer => peer.getSenders()
    .some(sender => sender.track?.kind === 'video' && sender.track.readyState === 'live')), null, { timeout: 5000 });
  const candidate = await owner.evaluate(async () => {
    const current = window.rtcMediaProof.connections.flatMap(peer => peer.getSenders())
      .find(sender => sender.track?.kind === 'video' && sender.track.readyState === 'live')?.track;
    if (!current) throw new Error('The sender lost its camera before the device switch');
    window.rtcMediaProof.cameraBeforeSwitch = current;
    const from = current.getSettings().deviceId;
    // Chromium's second synthetic input is a depth camera. Compare the two color inputs.
    const cameras = (await navigator.mediaDevices.enumerateDevices()).filter(option =>
      option.kind === 'videoinput' && option.deviceId);
    const device = cameras.length === 4 && cameras[0].deviceId === from ? cameras[3] : undefined;
    return { from, to: device?.deviceId, label: device?.label };
  });
  assert.ok(candidate.to && candidate.label, 'the Windows fixture exposes a second color camera');
  const inboundFrames = () => remote.evaluate(async () => {
    let count = 0;
    for (const peer of window.rtcMediaProof.connections) {
      for (const stat of (await peer.getStats()).values()) {
        if (stat.type === 'inbound-rtp' && stat.kind === 'video') count += stat.framesDecoded ?? 0;
      }
    }
    return count;
  });
  await owner.getByRole('region', { name: '通话控制' }).getByRole('button', { name: '设备', exact: true }).click();
  const panel = owner.getByRole('dialog', { name: '通话设备' });
  const option = panel.getByRole('button', { name: candidate.label, exact: true });
  await option.click();
  const outcome = await owner.waitForFunction(to => {
    const failure = document.querySelector('[role="dialog"] [role="alert"]')?.textContent;
    if (failure) return failure;
    return window.rtcMediaProof.cameraBeforeSwitch.readyState === 'ended' &&
      window.rtcMediaProof.connections.some(peer => peer.getSenders().some(sender => sender.track?.kind === 'video' &&
        sender.track.readyState === 'live' && sender.track.getSettings().deviceId === to));
  }, candidate.to, { timeout: 7000 });
  assert.equal(await outcome.jsonValue(), true, 'the camera switch publishes the selected device');
  assert.equal(await option.getAttribute('aria-pressed'), 'true');
  await panel.getByRole('button', { name: '关闭', exact: true }).click();
  try {
    await waitForReplacementCamera(remote, originalRemoteTrack);
  } catch (error) {
    await describeCameraControls(owner, 'replacement_video_missing');
    throw error;
  }
  const before = await inboundFrames();
  const until = Date.now() + 5000;
  while (Date.now() < until && await inboundFrames() <= before) await new Promise(resolve => setTimeout(resolve, 100));
  assert.ok(await inboundFrames() > before, 'the remote peer decodes new frames after switching cameras');
  await describeCameraControls(owner, 'switch_complete');
  console.log('rtc_desktop_device_switch=authorized_second_camera,old_capture_ended,remote_decoding_continues');
}

async function verifyWindowsAudioEndpoints(page, panel) {
  const endpoints = await page.evaluate(async () => {
    const devices = await navigator.mediaDevices.enumerateDevices();
    const capture = window.rtcMediaProof.tracks.find(track => track.kind === 'audio' && track.readyState === 'live');
    const input = devices.find(device => device.kind === 'audioinput' &&
      device.deviceId === capture?.getSettings().deviceId);
    const outputs = devices.filter(device => device.kind === 'audiooutput' && device.label &&
      device.deviceId && !['default', 'communications'].includes(device.deviceId));
    return { capture: input?.label || capture?.label, outputs: outputs.map(device => ({ label: device.label, id: device.deviceId })) };
  });
  assert.ok(endpoints.capture, 'the app acquired an active named physical input');
  assert.ok(endpoints.outputs.length >= 2, 'two physical Windows outputs are available');
  for (const output of endpoints.outputs.slice(0, 2)) {
    const option = panel.getByRole('button', { name: output.label, exact: true });
    await option.click();
    await page.waitForFunction(id => [...document.querySelectorAll('audio[data-rtc-remote-audio]')]
      .some(element => element.sinkId === id && element.currentTime > 0.15 && !element.paused), output.id, { timeout: 5000 });
    assert.equal(await option.getAttribute('aria-pressed'), 'true');
  }
  console.log(`rtc_windows_physical_audio=${JSON.stringify({ capture: endpoints.capture, outputs: endpoints.outputs.slice(0, 2).map(output => output.label) })}`);
}

async function ownedMediaPorts(provider) {
  if (!provider.useRust) return [provider.udpPort];
  const pid = provider.processHandle.pid;
  assert.ok(Number.isSafeInteger(pid) && pid > 0);
  const { stdout } = await promisify(execFile)('pwsh.exe', [
    '-NoProfile', '-NonInteractive', '-Command',
    `Get-NetUDPEndpoint -ErrorAction Stop | Where-Object OwningProcess -eq ${pid} | Select-Object -ExpandProperty LocalPort`,
  ], { windowsHide: true, timeout: 5000 });
  return stdout.trim().split(/\s+/).filter(Boolean).map(Number);
}

async function providerForPorts(providers, selectedPorts) {
  assert.ok(selectedPorts.length > 0);
  const ownership = await Promise.all(providers.map(async node => ({ node, ports: await ownedMediaPorts(node) })));
  const candidates = ownership.filter(({ ports }) => selectedPorts.every(port => ports.includes(port)));
  assert.equal(candidates.length, 1, 'all selected UDP ports must belong to one live fixture node');
  return candidates[0].node;
}

function postRustObservation(target, body, token) {
  return fetch(target, {
    method: 'POST', body: JSON.stringify(body), signal: AbortSignal.timeout(2000),
    headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
  });
}

async function verifyRustObservation(provider, page) {
  const call = await page.evaluate(async () => {
    const response = await window.syncwave.chat.request({ method: 'GET', path: '/v1/calls/active' });
    return response.data?.items.find(view => view.my_seat.on_this_device);
  });
  assert.ok(call?.call_id);
  const room = `rtc_${call.call_id}_${call.room_generation}`;
  const missingRoom = `rtc_${call.call_id}_99`;
  const nonce = randomBytes(16).toString('hex');
  const endpoint = '/internal/v1/rtc/room-observations';
  const url = new URL(endpoint, `http://${provider.observation.bind}`);
  const valid = { nonce, rooms: [room, missingRoom] };
  const { token } = provider.observation;
  const reply = await postRustObservation(url, valid, token);
  assert.equal(reply.status, 200);
  const observed = await reply.json();
  assert.equal(observed.nonce, nonce);
  assert.deepEqual(observed.rooms.map(row => row.room), valid.rooms);
  assert.equal(observed.rooms[0].participants.length, 2);
  assert.ok(observed.rooms[0].participants.every(row => /^p_/.test(row.identity) &&
    /^PA_/.test(row.sid) && row.joined_at_ms > 0));
  assert.equal(observed.rooms[1].participants.length, 0);
  for (const [target, body, credential, status] of [
    [url, valid, null, 401],
    [url, valid, 'wrong', 401],
    [url, { ...valid, rooms: [room, room] }, token, 400],
    [url, { ...valid, nonce: 'invalid' }, token, 400],
    [new URL(endpoint, provider.target), valid, token, 404],
  ]) {
    const result = await postRustObservation(target, body, credential);
    assert.equal(result.status, status);
    await result.body?.cancel();
  }
  console.log('rtc_rust_observation_private=two_active,empty_room,nonce_echo,unauthorized_and_invalid_rejected,public_404');
  return { room, callId: call.call_id };
}

async function verifyMediaFailover(exchange, pages, providers) {
  const microphones = failoverMuted ? [true, false] : [true, true];
  await Promise.all(pages.map(page => page.evaluate(() => {
    window.rtcMediaProof.newGenerations = [];
    window.syncwave.chat.realtime.onFrame(({ frame: raw }) => {
      const frame = JSON.parse(raw);
      if (frame.type === 'call.changed' && frame.data.media_kind === 'video' &&
          frame.data.my_seat.on_this_device && frame.data.room_generation > 1) {
        window.rtcMediaProof.newGenerations.push(frame.data.room_generation);
      }
    });
  })));
  const selectedPorts = await Promise.all(pages.map(page => page.evaluate(async () => {
    const ports = [];
    for (const peer of window.rtcMediaProof.connections) {
      if (peer.connectionState !== 'connected') continue;
      const report = await peer.getStats();
      for (const stat of report.values()) {
        if (stat.type !== 'transport' || !stat.selectedCandidatePairId) continue;
        const candidate = report.get(report.get(stat.selectedCandidatePairId)?.remoteCandidateId);
        if (candidate?.protocol === 'udp') ports.push(candidate.port);
      }
    }
    return [...new Set(ports)];
  })));
  assert.equal(selectedPorts[0].length, 1);
  assert.equal(selectedPorts[1].length, 1);
  if (!rustDesktopSfu) assert.deepEqual(selectedPorts[1], selectedPorts[0]);
  const previous = await providerForPorts(providers, selectedPorts.flat());
  const standby = providers.find(node => node !== previous);
  assert.ok(previous && standby && standby.processHandle.exitCode === null);
  const oldBinding = rustDesktopSfu ? await verifyRustObservation(previous, pages[0]) : undefined;
  const oldTracks = await Promise.all(pages.map(page => page.evaluate(() =>
    window.rtcMediaProof.tracks.filter(track => track.readyState === 'live').map(track => track.id))));
  assert.deepEqual(oldTracks.map(tracks => tracks.length), microphones.map(active => active ? 2 : 1));
  const oldGrant = failoverPartition ? await pages[0].evaluate(async callId => {
    const result = await window.syncwave.rtc.authorize(callId, 'connect');
    return result.ok ? result.data : null;
  }, oldBinding.callId) : null;
  const originalGrantStatus = async () => {
    const response = await fetch(new URL('/rtc/validate', previous.target), {
      headers: { authorization: `Bearer ${oldGrant.token}` }, signal: AbortSignal.timeout(2500),
    });
    await response.body?.cancel();
    return response.status;
  };
  if (failoverPartition) {
    assert.equal(oldGrant?.room_generation, 1);
    assert.equal(await originalGrantStatus(), 200);
  }

  const started = performance.now();
  const faultAt = Date.now();
  let duringPartition;
  if (failoverPartition) {
    await previous.faultLinks.cut();
    assert.equal(previous.processHandle.exitCode, null);
    duringPartition = originalGrantStatus().catch(() => null);
  } else {
    await new Promise(resolve => { previous.processHandle.once('exit', resolve); previous.processHandle.kill(); });
  }
  const probe = (page, index) => page.evaluate(async ({ port, tracks }) => {
    const captures = window.rtcMediaProof.tracks;
    const retired = captures.filter(track => tracks.includes(track.id)).every(track => track.readyState === 'ended');
    const live = captures.filter(track => !tracks.includes(track.id) && track.readyState === 'live').map(track => track.kind);
    const media = { audio: false, video: false };
    const observedPorts = [];
    for (const peer of window.rtcMediaProof.connections) {
      if (peer.connectionState !== 'connected') continue;
      const report = await peer.getStats();
      for (const stat of report.values()) {
        if (stat.type !== 'inbound-rtp') continue;
        const transport = report.get(stat.transportId);
        const remote = report.get(report.get(transport?.selectedCandidatePairId)?.remoteCandidateId);
        if (!remote || remote.protocol !== 'udp' || (port !== null && remote.port !== port)) continue;
        observedPorts.push(remote.port);
        if (stat.kind === 'audio' && stat.totalSamplesReceived > 0 && stat.totalAudioEnergy > 0) media.audio = true;
        if (stat.kind === 'video' && stat.framesDecoded > 0) media.video = true;
      }
    }
    const audioPlaying = [...document.querySelectorAll('audio[data-rtc-remote-audio]')]
      .some(element => !element.paused && element.currentTime > 0.15);
    const videoPlaying = [...document.querySelectorAll('video[data-rtc-remote-video]')]
      .some(element => element.videoWidth > 0 && element.currentTime > 0);
    return { media, retired, live, observedPorts: [...new Set(observedPorts)], audioPlaying, videoPlaying,
      newGenerations: window.rtcMediaProof.newGenerations };
  }, { port: rustDesktopSfu ? null : standby.udpPort, tracks: oldTracks[index] });
  let observed;
  let recovered = false;
  while (performance.now() - started < 12000) {
    observed = await Promise.all(pages.map(probe));
    recovered = observed.every((client, index) => client.retired && client.live.includes('audio') === microphones[index] &&
      client.live.includes('video') && client.media.audio === microphones[1 - index] && client.media.video &&
      client.audioPlaying === microphones[1 - index] && client.videoPlaying && client.newGenerations.includes(2));
    if (recovered) break;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  const recoveryMs = Math.ceil(performance.now() - started);
  const newPorts = recovered ? await ownedMediaPorts(standby) : [];
  if (recovered && rustDesktopSfu) {
    assert.ok(observed.every(client => client.observedPorts.length > 0 &&
      client.observedPorts.every(port => newPorts.includes(port))));
  }
  console.log(`rtc_desktop_failover_observation=${JSON.stringify({ oldPorts: selectedPorts.flat(), newPorts, microphones, clients: observed })}`);
  assert.ok(recovered, 'both desktop clients must decode and play audio and video on the new media node');
  assert.ok(recoveryMs <= 12000);
  if (failoverPartition) {
    const oldPorts = selectedPorts.flat();
    for (const until = Date.now() + 1000; Date.now() < until && oldPorts.some(port => !previous.egress.has(port));) {
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    assert.equal(previous.processHandle.exitCode, null);
    const oldEgress = oldPorts.map(port => previous.egress.get(port));
    assert.ok(oldEgress.every(last => last > 0 && last <= faultAt + 3000), 'partitioned media must stop sending within 3 seconds');
    assert.equal(await duringPartition, 503);
    await previous.faultLinks.open();
    const { bind, token } = previous.observation;
    const nonce = randomBytes(16).toString('hex');
    const response = await postRustObservation(`http://${bind}/internal/v1/rtc/room-observations`, { nonce, rooms: [oldBinding.room] }, token);
    assert.equal(response.status, 200);
    assert.deepEqual(await response.json(), { nonce, rooms: [{ room: oldBinding.room, participants: [] }] });
    assert.ok(Date.parse(oldGrant.expires_at) > Date.now());
    assert.equal(await originalGrantStatus(), 403);
    assert.equal(previous.processHandle.exitCode, null);
    console.log(`rtc_rust_partition_egress=${JSON.stringify({ faultAt, oldPorts, observedLastMs: oldEgress.map(last => last - faultAt),
      oldProcessAlive: true, healedOldRoomEmpty: true, oldGrantDuringPartition: 503, healedOldGrant: 403 })}`);
  }
  const fault = failoverPartition ? 'old_node_partitioned' : 'old_node_terminated';
  console.log(`rtc_desktop_media_failover=${fault},authorized_audio_playing,both_video_rendering,old_tracks_ended recovery_ms=${recoveryMs}`);
  await writeFile(path.join(exchange, 'desktop-failover-recovered'), 'yes');
  await fixtureFile(exchange, 'desktop-failover-confirmed');
}

async function drainSamples(pages, kind) {
  let samples;
  for (const deadline = performance.now() + 5000; performance.now() < deadline;) {
    samples = await Promise.all(pages.map(page => page.evaluate(async mediaKind => {
      const element = document.querySelector(mediaKind === 'audio' ? 'audio[data-rtc-remote-audio]' : 'video[data-rtc-remote-video]');
      if (!element || element.paused || element.currentTime <= 0) return null;
      for (const peer of window.rtcMediaProof.connections) {
        if (peer.connectionState !== 'connected') continue;
        const report = await peer.getStats();
        for (const stat of report.values()) {
          if (stat.type !== 'inbound-rtp' || stat.kind !== mediaKind) continue;
          const count = mediaKind === 'audio' ? stat.totalSamplesReceived : stat.framesDecoded;
          if (!(count > 0)) continue;
          const transport = report.get(stat.transportId);
          const remote = report.get(report.get(transport?.selectedCandidatePairId)?.remoteCandidateId);
          if (remote?.protocol === 'udp') return { id: stat.id, port: remote.port, count };
        }
      }
      return null;
    }, kind)));
    if (samples.every(Boolean)) break;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  assert.ok(samples?.every(Boolean), `both clients must play actual ${kind}`);
  return samples;
}

async function startStandaloneTurn(t, password, port = 0, issuedTls = false) {
  const certificates = process.env.SYNCWAVE_RTC_TURN_CERTIFICATE_DIRECTORY;
  const child = spawn(issuedTls ? rustTurnProbe : turnRestartProbe ?? weakTurnProbe,
    [issuedTls ? '--standalone-tls-rest' : '--standalone-udp', String(port)], {
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'pipe'],
    env: { ...process.env, ...(issuedTls ? {
      SYNCWAVE_R0_TURN_TRANSPORT: 'tls', SYNCWAVE_R0_TURN_REST_SECRET: password,
      SYNCWAVE_R0_TURN_TLS_HOST: turnDomain, SYNCWAVE_R0_TURN_TLS_CERT: path.join(certificates, 'turn.pem'),
      SYNCWAVE_R0_TURN_TLS_KEY: path.join(certificates, 'turn-key.pem'),
    } : { SYNCWAVE_R0_TURN_TRANSPORT: 'udp', SYNCWAVE_R0_TURN_STANDALONE_PASSWORD: password }) },
  });
  let childError;
  child.on('error', error => { childError = error.code; });
  child.stdin.on('error', error => { childError ??= error.code; });
  child.stderr.resume();
  const closed = new Promise(resolve => child.once('close', resolve));
  t.after(async () => {
    if (child.exitCode === null && child.signalCode === null && !childError) child.kill();
    await closed;
  });
  const reader = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  async function response(expected) {
    let timer;
    try {
      const item = await Promise.race([
        reader.next(),
        new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('TURN probe response timed out')), 3000); }),
      ]);
      assert.ok(!item.done, `TURN probe closed (${childError ?? child.exitCode})`);
      const message = JSON.parse(item.value);
      assert.equal(message.type, expected);
      return message;
    } finally {
      clearTimeout(timer);
    }
  }
  const ready = await response('ready');
  return { port: ready.port, password, pid: child.pid,
    ...(issuedTls && { url: `turns:${turnDomain}:${ready.port}?transport=tcp` }),
    async terminate() { assert.ok(child.kill()); await closed; },
    async allocations() {
      child.stdin.write('stats\n');
      return (await response('stats')).allocations;
    } };
}

const relayAudioSample = page => page.evaluate(async () => {
  const audioPlaying = [...document.querySelectorAll('audio[data-rtc-remote-audio]')]
    .some(element => !element.paused && element.currentTime > 0.15);
  for (const peer of [...window.rtcMediaProof.connections].reverse()) {
    if (peer.connectionState === 'closed') continue;
    const report = await peer.getStats();
    for (const stat of report.values()) {
      if (stat.type !== 'inbound-rtp' || stat.kind !== 'audio') continue;
      const transport = report.get(stat.transportId);
      const pair = report.get(transport?.selectedCandidatePairId);
      const candidate = report.get(pair?.localCandidateId);
      if (candidate?.candidateType !== 'relay' || candidate.relayProtocol !== 'udp') continue;
      return { id: stat.id, packets: stat.packetsReceived, samples: stat.totalSamplesReceived,
        energy: stat.totalAudioEnergy, relayPort: candidate.port, audioPlaying, ice: peer.iceConnectionState,
        iceStats: transport?.iceState ?? null, pairResponses: pair?.responsesReceived ?? null };
    }
  }
  return null;
});

async function verifyStandaloneTurnRestart(t, exchange, pages, relay) {
  let initial;
  for (const deadline = performance.now() + 5000; performance.now() < deadline;) {
    initial = await Promise.all(pages.map(relayAudioSample));
    if (initial.every(side => side?.samples > 0 && side.energy > 0 && side.audioPlaying)) break;
    await new Promise(resolve => setTimeout(resolve, 60));
  }
  assert.ok(initial?.every(side => side?.samples > 0 && side.energy > 0 && side.audioPlaying));
  const initialAllocations = await relay.allocations();
  assert.ok(initialAllocations >= 2);
  const stoppedAt = performance.now();
  await relay.terminate();
  let silent = false;
  let quietSince = stoppedAt;
  let lastPackets = initial.map(side => side.packets);
  let observedStop;
  while (performance.now() - stoppedAt < 3000) {
    observedStop = await Promise.all(pages.map(relayAudioSample));
    const packets = observedStop.map((side, i) => side?.packets ?? lastPackets[i]);
    if (packets.some((count, i) => count !== lastPackets[i])) quietSince = performance.now();
    lastPackets = packets;
    if (performance.now() - quietSince >= 400) { silent = true; break; }
    await new Promise(resolve => setTimeout(resolve, 60));
  }
  const stopUpperMs = Math.ceil(performance.now() - stoppedAt);
  assert.ok(silent, 'both relay audio streams must stop reaching clients after the process exits');
  const hold = Math.max(0, turnOutageMs - (performance.now() - stoppedAt));
  await new Promise(resolve => setTimeout(resolve, hold));
  const restarting = performance.now();
  const replacement = await startStandaloneTurn(t, relay.password, relay.port);
  assert.notEqual(replacement.pid, relay.pid);
  let recovered = false;
  let restored;
  let newAllocations = 0;
  const iceTransitions = [];
  let previousIce;
  while (performance.now() - restarting < 12000) {
    restored = await Promise.all(pages.map(relayAudioSample));
    const states = restored.map(side => [side?.ice, side?.iceStats]);
    const encoded = JSON.stringify(states);
    if (encoded !== previousIce) {
      previousIce = encoded;
      iceTransitions.push({ elapsedMs: Math.ceil(performance.now() - stoppedAt), states });
    }
    newAllocations = await replacement.allocations();
    recovered = newAllocations >= 2 && restored.every((side, i) =>
      side?.energy > 0 && side.audioPlaying &&
      (side.id !== initial[i].id ? side.packets > 0 : side.packets > lastPackets[i] + 4));
    if (recovered) break;
    await new Promise(resolve => setTimeout(resolve, 70));
  }
  console.log(`rtc_desktop_turn_restart=${JSON.stringify({
    recovered, stopUpperMs, requestedOutageMs: turnOutageMs, recoveryMs: Math.ceil(performance.now() - restarting),
    totalMs: Math.ceil(performance.now() - stoppedAt), initialAllocations, newAllocations,
    initial, observedStop, restored, iceTransitions,
  })}`);
  assert.ok(recovered, 'restored TURN relay must carry fresh decoded audio to both Windows clients');
  await writeFile(path.join(exchange, 'desktop-turn-restarted-media-restored'), 'yes');
  await fixtureFile(exchange, 'desktop-turn-restart-confirmed');
}

function assertDrainContinuity(before, after) {
  for (let i = 0; i < before.length; i++) {
    assert.equal(after[i].id, before[i].id);
    assert.equal(after[i].port, before[i].port);
    assert.ok(after[i].count > before[i].count, 'the existing call must keep decoding media');
  }
}

test('Windows packages establish authorized calls through the configured media topology',
  { timeout: latencyTrials ? 60_000 + latencyTrials * (latencyVideoOnly ? 1 : 2) * 62_000 : 250_000 + cameraEnduranceCycles * 35_000 }, async t => {
  const exchange = process.env.SYNCWAVE_RTC_DESKTOP_EXCHANGE;
  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE;
  assert.ok(exchange && executablePath);
  const relay = await signalRelay(exchange, t);
  const standbyRelay = failoverMode || drainMode ? await signalRelay(exchange, t, 'desktop-standby-signal-origin.txt') : null;
  const fixture = JSON.parse(await fixtureFile(exchange, 'desktop-ready.json'));
  const endpoints = fixture.endpoints ?? JSON.parse(await fixtureFile(exchange, 'desktop-host-endpoints.json'));
  const issuedDesktopTurn = rustDesktopSfu && Boolean(turnMode);
  const externalTurn = turnRestartProbe || weakTurnProbe || issuedDesktopTurn
    ? await startStandaloneTurn(t, randomBytes(32).toString('hex'), 0, issuedDesktopTurn) : null;
  let weakLinks;
  if (weakTurnProbe) {
    const seed = Number(process.env.SYNCWAVE_RTC_DESKTOP_TURN_WEAKNET_SEED);
    assert.ok(Number.isInteger(seed) && seed > 0 && seed <= 0x7fffffff);
    const flowCapacity = latencyTrials ? 64 : 16;
    weakLinks = await Promise.all([startWeakTurnLink(t, externalTurn.port, seed, 'caller', flowCapacity),
      startWeakTurnLink(t, externalTurn.port, seed ^ 0x26eb018a, 'callee', flowCapacity)]);
    externalTurn.ports = weakLinks.map(link => link.port);
    await weakTurnObservation(exchange, { kind: 'profile', seed, profile: weakTurnProfile, relayPort: externalTurn.port, linkPorts: externalTurn.ports });
  }
  const settings = { ...relay, endpoints, origin: standbyRelay ? [relay.origin, standbyRelay.origin].join(',') : relay.origin, externalTurn };
  if (process.env.SYNCWAVE_RTC_DESKTOP_PHYSICAL_AUDIO !== 'true' && process.env.SYNCWAVE_RTC_DESKTOP_DEVICE_SWITCH !== 'true') {
    await writeFixtureCamera(exchange);
  }
  const provider = await windowsProvider(t, exchange, settings.endpoints.collaboration, fixture.provider, externalTurn);
  relay.setTarget(provider.target);
  const standby = standbyRelay
    ? await windowsProvider(t, exchange, settings.endpoints.collaboration, fixture.standby, undefined, engineRollback || rustDesktopSfu)
    : null;
  if (standby) standbyRelay.setTarget(standby.target);
  const [callerApp, calleeApp] = await Promise.all([
    desktop(t, executablePath, exchange, fixture.caller, 'caller', settings),
    desktop(t, executablePath, exchange, fixture.callee, 'callee', settings),
  ]);
  const caller = callerApp.page;
  const callee = calleeApp.page;
  if (weakLinks && weakTurnWarmup === 'peer') {
    const warmPeer = await Promise.all([caller, callee].map(page => page.evaluate(() => {
      const start = Date.now();
      const peer = new RTCPeerConnection({ iceServers: [] });
      const ready = Date.now();
      const gathered = peer.iceGatheringState;
      peer.close();
      return { start, ready, gathered, captured: window.rtcMediaProof.tracks.length };
    })));
    assert.ok(warmPeer.every(peer => peer.gathered === 'new' && peer.captured === 0));
    assert.ok(weakLinks.every(link => link.snapshot().flows === 0), 'local RTC warmup must not contact TURN');
    await weakTurnObservation(exchange, { kind: 'peer-warmup', warmPeer });
  }
  if (weakLinks && weakTurnWarmup === 'certificate') {
    const certificate = await Promise.all([caller, callee].map(page => page.evaluate(async () => {
      const start = Date.now();
      const pending = RTCPeerConnection.generateCertificate({ name: 'ECDSA', namedCurve: 'P-256' });
      const scheduled = Date.now();
      await pending;
      return { start, scheduled, ready: Date.now(), captured: window.rtcMediaProof.tracks.length };
    })));
    assert.ok(certificate.every(peer => peer.captured === 0));
    assert.ok(weakLinks.every(link => link.snapshot().flows === 0), 'local certificate creation must not contact TURN');
    await weakTurnObservation(exchange, { kind: 'certificate-warmup', certificate });
  }
  if (weakLinks && weakTurnWarmup === 'isolated-renderer') {
    const blank = path.join(exchange, 'rtc-setup-blank.html');
    await writeFile(blank, '<!doctype html><title>RTC setup fixture</title>');
    const isolated = await Promise.all([callerApp.app, calleeApp.app].map(app => warmIsolatedDesktopPeer(app, blank)));
    assert.ok(isolated.every(peer => peer.gathered === 'new' && peer.auxiliaryPid && peer.foregroundPid && peer.auxiliaryPid !== peer.foregroundPid));
    assert.ok(weakLinks.every(link => link.snapshot().flows === 0), 'local RTC warmup must not contact TURN');
    await weakTurnObservation(exchange, { kind: 'isolated-renderer-warmup', isolated });
  }
  if (weakLinks && weakTurnWarmup === 'application') {
    const startup = await Promise.all([callerApp.app, calleeApp.app].map(app => app.evaluate(({ BrowserWindow }) => {
      const marks = (name) => performance.getEntriesByName(name).map(({ startTime }) => performance.timeOrigin + startTime);
      return { start: marks('rtc-warmup-start'), ready: marks('rtc-warmup-ready'), failed: marks('rtc-warmup-failed'), windows: BrowserWindow.getAllWindows().length };
    })));
    await weakTurnObservation(exchange, { kind: 'application-warmup', startup });
    assert.ok(startup.every(side => side.start.length === 1 && side.ready.length === 1 && !side.failed.length && side.windows === 1),
      'the packaged application must complete and reclaim its one startup warmup before this signed-in trial');
    assert.ok(weakLinks.every(link => link.snapshot().flows === 0), 'startup warmup must not contact TURN');
  }
  const physicalAudio = process.env.SYNCWAVE_RTC_DESKTOP_PHYSICAL_AUDIO === 'true';
  if (fixture.guest) {
    const guest = await desktop(t, executablePath, exchange, fixture.guest, 'guest', settings);
    await verifyGroupCall(callerApp, calleeApp, guest, fixture, exchange);
    return;
  }
  await assertDenied(callee, { audio: true });
  await caller.locator(`[data-room-id="${fixture.room}"] button`).first().click();
  if (latencyTrials) {
    assert.ok((weakLinks || healthyDirect) && Number.isInteger(latencyTrials) && latencyTrials > 0 && latencyTrials <= 1000);
    await runLatencyTrials(exchange, [callerApp, calleeApp], weakLinks, provider, latencyTrials, latencyVideoOnly);
    return;
  }
  if (fixture.verifySummary) {
    await callee.locator(`[data-room-id="${fixture.room}"] button`).first().click();
    await Promise.all([caller, callee].map(page => page.evaluate(room => {
      window.rtcMediaProof.callSummaryFrames = [];
      window.syncwave.chat.realtime.onFrame(({ frame: raw }) => {
        const frame = JSON.parse(raw);
        if (frame.type === 'message.created' && frame.data.room_id === room && frame.data.content_type === 'rtc_call_summary') {
          window.rtcMediaProof.callSummaryFrames.push({ id: frame.data.message_id, content: JSON.parse(frame.data.content) });
        }
      });
    }, fixture.room)));
  }
  const incomingFocus = callee.getByRole('navigation', { name: '主导航' }).getByRole('button', { name: '消息', exact: true });
  if (checkCallLayout) await incomingFocus.focus();
  await caller.getByRole('button', { name: '发起语音通话', exact: true }).click();
  const answerAudio = callee.getByRole('button', { name: '接听', exact: true });
  if (process.env.SYNCWAVE_RTC_UI_EVIDENCE) {
    await answerAudio.waitFor({ state: 'visible' });
    await captureCallSurface(caller, 'outgoing-audio');
    await captureCallSurface(callee, 'incoming-audio');
  }
  if (checkCallLayout) {
    await answerAudio.waitFor();
    assert.equal(await incomingFocus.evaluate(button => button === document.activeElement), true, 'incoming call must not take workspace focus');
  }
  if (weakLinks) await answerAudio.waitFor({ state: 'visible' });
  const audioAnchor = Date.now();
  const audioAccepted = performance.now();
  await answerAudio.click();
  const audioClickMs = Math.ceil(performance.now() - audioAccepted);
  if (turnMode === 'turn-tls-untrusted') {
    await verifyUntrustedTurn(callerApp, calleeApp, exchange, issuedDesktopTurn ? externalTurn.port : 443);
    if (issuedDesktopTurn) {
      const allocations = await externalTurn.allocations();
      assert.equal(allocations, 0);
      console.log('rtc_desktop_rust_turn_allocations=0');
    }
    return;
  }
  try {
    await Promise.all([caller, callee].map(page => page.getByRole('button', { name: '开启麦克风', exact: true }).waitFor({ timeout: 12000 })));
  } catch (error) {
    for (const [name, page] of [['caller', caller], ['callee', callee]]) {
      const state = await page.evaluate(async () => ({
        controls: document.querySelector('section[aria-label="通话控制"]')?.textContent,
        peers: await Promise.all(window.rtcMediaProof.connections.map(async peer => ({
          connection: peer.connectionState, ice: peer.iceConnectionState,
          candidates: [...(await peer.getStats()).values()].filter(stat => ['remote-candidate', 'local-candidate', 'candidate-pair'].includes(stat.type))
            .map(stat => ({ type: stat.type, protocol: stat.protocol, port: stat.port, state: stat.state , nominated: stat.nominated })),
        }))),
      }));
      console.log(`rtc_desktop_failure_${name}=${JSON.stringify(state)}`);
    }
    throw error;
  }
  const audioControlsMs = Math.ceil(performance.now() - audioAccepted);
  if (process.env.SYNCWAVE_RTC_DESKTOP_DEVICE_CHECK === 'true') {
    const region = callee.getByRole('region', { name: '通话控制' });
    const settingsButton = region.getByRole('button', { name: '设备', exact: true });
    await settingsButton.click({ timeout: 5000 });
    const settingsPanel = callee.getByRole('dialog', { name: '通话设备' });
    await settingsPanel.getByRole('heading', { name: '麦克风' }).waitFor();
    await settingsPanel.getByRole('heading', { name: '扬声器' }).waitFor();
    await captureCallSurface(callee, 'audio-devices');
    assert.equal(await callee.evaluate(() => window.rtcMediaProof.tracks.length), 0, 'opening the chooser does not begin capture');
    await settingsPanel.getByRole('button', { name: '关闭', exact: true }).click();
  }
  if (!physicalAudio) await assertDenied(callee, { video: true });
  await Promise.all([caller, callee].map(page => page.getByRole('button', { name: '开启麦克风', exact: true }).click()));
  const microphoneClickMs = Math.ceil(performance.now() - audioAccepted);
  const weakAudioOutput = weakLinks ? Promise.allSettled([caller, callee].map(async page => {
    await waitForWeakTurnOutput(page, 'audio');
    return Math.ceil(performance.now() - audioAccepted);
  })) : null;
  const audioCamera = await callee.evaluate(async () => {
    const calls = await window.syncwave.chat.request({ method:'GET', path:'/v1/calls/active' });
    const own = calls.data.items.find(call => call.my_seat.on_this_device);
    return window.syncwave.rtc.authorize(own.call_id, 'camera');
  });
  assert.equal(audioCamera.error?.code, 'rtc_source_forbidden');
  if (!physicalAudio) await assertDenied(callee, { audio: true, video: true });
  if (weakAudioOutput) {
    const measured = await weakAudioOutput;
    const firstAudio = measured.map(result => result.status === 'fulfilled' ? result.value : null);
    await weakTurnObservation(exchange, { kind: 'audio-timeline', audioClickMs, audioControlsMs, microphoneClickMs, firstAudio });
    await recordWeakTurnSetup(exchange, 'audio', audioAnchor, [callerApp, calleeApp], weakLinks);
    for (const result of measured) if (result.status === 'rejected') throw result.reason;
    await observeWeakTurnMedia(exchange, [caller, callee], weakLinks, provider.udpPort, 'audio', firstAudio);
  } else {
    await Promise.all([caller, callee].map(waitForAudio));
    await captureCallSurface(callee, 'connected-audio');
    if (checkCallLayout) await verifyCompactCall(callee);
  }
  if (turnMode) {
    await assertSelectedTurnPath(caller, 'caller_audio');
    await assertSelectedTurnPath(callee, 'callee_audio');
  }
  if (process.env.SYNCWAVE_RTC_DESKTOP_DEVICE_CHECK === 'true') {
    await callee.getByRole('region', { name: '通话控制' }).getByRole('button', { name: '设备', exact: true }).click();
    const devicePanel = callee.getByRole('dialog', { name: '通话设备' });
    await devicePanel.getByRole('button', { name: '系统默认扬声器', exact: true }).click({ timeout: 5000 });
    await callee.waitForFunction(() => [...document.querySelectorAll('audio[data-rtc-remote-audio]')]
      .some(element => element.sinkId === 'default' && element.currentTime > 0.1));
    if (physicalAudio) await verifyWindowsAudioEndpoints(callee, devicePanel);
    await devicePanel.getByRole('button', { name: '关闭', exact: true }).click();
    console.log('rtc_desktop_devices=list_without_capture,default_speaker_applied,remote_playback');
  }
  await caller.getByRole('button', { name: '关闭麦克风', exact: true }).click();
  await caller.waitForFunction(() => window.rtcMediaProof.tracks.every(track => track.readyState === 'ended'));
  await caller.getByRole('button', { name: '开启麦克风', exact: true }).click();
  await caller.waitForFunction(() => window.rtcMediaProof.tracks.length >= 2 &&
    window.rtcMediaProof.tracks.some(track => track.readyState === 'live'));
  const drainAudioBaseline = drainMode ? await drainSamples([caller, callee], 'audio') : null;
  await writeFile(path.join(exchange, 'desktop-audio-decoded'), 'yes');
  await fixtureFile(exchange, 'desktop-authority-active');
  if (turnRestartProbe) await verifyStandaloneTurnRestart(t, exchange, [caller, callee], externalTurn);
  let drainedProvider;
  if (drainMode) {
    await fixtureFile(exchange, 'desktop-drain-active');
    await new Promise(resolve => setTimeout(resolve, 650));
    const drainedAudio = await drainSamples([caller, callee], 'audio');
    assertDrainContinuity(drainAudioBaseline, drainedAudio);
    drainedProvider = await providerForPorts([provider, standby], drainedAudio.map(sample => sample.port));
    if (engineRollback) assert.equal(drainedProvider, provider, 'the existing Go call must keep its media node');
    await writeFile(path.join(exchange, 'desktop-drain-stable'), 'yes');
    await fixtureFile(exchange, 'desktop-drain-stable-confirmed');
    console.log(`rtc_desktop_drain_audio=${JSON.stringify({ before: drainAudioBaseline, after: drainedAudio })}`);
  }
  const dependency = process.env.SYNCWAVE_RTC_DESKTOP_DEPENDENCY_RESTART;
  if (dependency) await verifyDependencyRestart(exchange, [caller, callee], dependency);
  const leaveAudio = callee.getByRole('button', { name: '离开通话', exact: true });
  if (checkCallLayout) {
    await leaveAudio.focus();
    await leaveAudio.press('Enter');
  } else {
    await leaveAudio.click();
  }
  for (const page of [caller, callee]) {
    await page.getByRole('region', { name: '通话控制', exact: true }).waitFor({ state: 'hidden' });
    await page.waitForFunction(() => window.rtcMediaProof.tracks.length > 0 &&
      window.rtcMediaProof.tracks.every(track => track.readyState === 'ended') &&
      !document.querySelector('audio[data-rtc-remote-audio]'));
  }
  await assertDenied(callee, { audio: true });
  if (checkCallLayout) {
    await callee.waitForFunction(() =>
      document.activeElement?.closest('nav[aria-label="主导航"]') && document.activeElement.getAttribute('aria-current') === 'page');
    console.log('rtc_ui_leave=keyboard_ended_call,focus_returned_to_current_workspace');
  }
  await writeFile(path.join(exchange, 'desktop-audio-ended'), 'yes');
  console.log(`rtc_windows_audio=two_packed_apps,pinned_wss,${turnMode ? 'turn_tls' : 'udp'},bidirectional_decoded_playback,real_permissions,mute_releases_capture,cleanup`);
  if (fixture.verifySummary) {
    const summary = JSON.parse(await fixtureFile(exchange, 'desktop-summary.json'));
    const minutes = String(Math.floor(summary.duration / 60)).padStart(2, '0');
    const seconds = String(summary.duration % 60).padStart(2, '0');
    const label = `语音通话 ${minutes}:${seconds}`;
    const readSummaryRow = async page => {
      const row = page.locator(`[data-message-id="${summary.id}"]`);
      await row.waitFor({ timeout: 15000 });
      assert.equal(await row.count(), 1);
      const pill = row.locator('span').first();
      assert.equal(await pill.evaluate(node => node.firstChild.textContent), label);
      assert.equal(await row.locator('button, img').count(), 0);
      await page.locator(`[data-room-id="${fixture.room}"]`).getByText(label, { exact: true }).waitFor({ timeout: 15000 });
      const contrast = await pill.evaluate(node => {
        const canvas = document.createElement('canvas');
        const context = canvas.getContext('2d', { willReadFrequently: true });
        const style = getComputedStyle(node);
        const luminance = color => {
          context.clearRect(0, 0, 1, 1);
          context.fillStyle = color;
          context.fillRect(0, 0, 1, 1);
          const pixels = context.getImageData(0, 0, 1, 1).data;
          return [0.2126, 0.7152, 0.0722].reduce((sum, weight, channel) => {
            const value = pixels[channel] / 255;
            return sum + weight * (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
          }, 0);
        };
        const foreground = luminance(style.color);
        const background = luminance(style.backgroundColor);
        return (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05);
      });
      assert.ok(contrast >= 4.5, `summary contrast=${contrast.toFixed(2)}`);
      return contrast;
    };
    for (const page of [caller, callee]) {
      await page.waitForFunction(id => window.rtcMediaProof.callSummaryFrames.some(frame => frame.id === id), summary.id);
      const frame = await page.evaluate(id => window.rtcMediaProof.callSummaryFrames.find(frame => frame.id === id), summary.id);
      assert.deepEqual(frame.content, { media_kind: 'audio', outcome: 'connected', duration_seconds: summary.duration });
      await readSummaryRow(page);
    }
    await callee.reload();
    await callee.locator(`[data-room-id="${fixture.room}"] button`).first().click({ timeout: 15000 });
    const contrast = await readSummaryRow(callee);
    console.log(`rtc_summary_desktop=two_live_ws_frames,one_system_row_per_client,room_preview,history_survives_reload contrast=${contrast.toFixed(2)}`);
    await writeFile(path.join(exchange, 'desktop-summary-visible'), 'yes');
  }
  if (fixture.verifyVideo) {
    if (drainMode) await fixtureFile(exchange, 'desktop-drain-placement-ready');
    const switching = process.env.SYNCWAVE_RTC_DESKTOP_DEVICE_SWITCH === 'true';
    await caller.getByRole('button', { name: '发起视频通话', exact: true }).click();
    const answerVideo = callee.getByRole('button', { name: '接听', exact: true });
    if (weakLinks) await answerVideo.waitFor({ state: 'visible' });
    const videoAnchor = Date.now();
    const videoAccepted = performance.now();
    await answerVideo.click();
    const videoClickMs = Math.ceil(performance.now() - videoAccepted);
    await Promise.all([caller, callee].map(page => page.getByRole('button', { name: '开启摄像头', exact: true }).waitFor({ timeout: 12000 })));
    const videoControlsMs = Math.ceil(performance.now() - videoAccepted);
    await assertDenied(callee, { video: true });
    await caller.getByRole('button', { name: '开启摄像头', exact: true }).click();
    if (!switching) await callee.getByRole('button', { name: '开启摄像头', exact: true }).click();
    if (weakLinks) {
      const cameraClickMs = Math.ceil(performance.now() - videoAccepted);
      const firstVideo = await Promise.all([caller, callee].map(async page => {
        await waitForWeakTurnOutput(page, 'video');
        return Math.ceil(performance.now() - videoAccepted);
      }));
      await weakTurnObservation(exchange, { kind: 'video-timeline', videoClickMs, videoControlsMs, cameraClickMs, firstVideo });
      await recordWeakTurnSetup(exchange, 'video', videoAnchor, [callerApp, calleeApp], weakLinks);
      await observeWeakTurnMedia(exchange, [caller, callee], weakLinks, provider.udpPort, 'video', firstVideo);
      const allocations = await externalTurn.allocations();
      await weakTurnObservation(exchange, { kind: 'allocations', allocations });
      assert.ok(allocations >= 2, 'the real relay must allocate for both shaped endpoints');
      await Promise.all([caller, callee].map(page => page.getByRole('button', { name: '开启麦克风', exact: true }).click()));
      await Promise.all([caller, callee].map(page => waitForWeakTurnOutput(page, 'audio')));
      await verifyWeakTurnBurst(exchange, caller, weakLinks[0]);
    } else {
      await waitForVideo(callee);
      if (!switching) await waitForVideo(caller);
      await captureCallSurface(callee, 'connected-video');
      if (checkCallLayout) await verifyVideoLayout(calleeApp);
    }
    if (turnMode) {
      await assertSelectedTurnPath(caller, 'caller_video');
      await assertSelectedTurnPath(callee, 'callee_video');
      if (issuedDesktopTurn) {
        const allocations = await externalTurn.allocations();
        assert.ok(allocations >= 2);
        console.log(`rtc_desktop_rust_turn_allocations=${allocations}`);
      }
    }
    if (switching) await verifyCameraSwitch(caller, callee);
    const beforeClose = await remoteCameraId(callee);
    assert.ok(beforeClose);
    try {
      await caller.getByRole('button', { name: '关闭摄像头', exact: true }).click({ timeout: 8000 });
    } catch (error) {
      if (switching) await describeCameraControls(caller, 'close_unavailable');
      throw error;
    }
    await callee.locator('video[data-rtc-remote-video]').waitFor({ state:'hidden' });
    await caller.waitForFunction(() => window.rtcMediaProof.tracks.some(track => track.kind === 'video') &&
      window.rtcMediaProof.tracks.filter(track => track.kind === 'video').every(track => track.readyState === 'ended'));
    await caller.getByRole('button', { name: '开启摄像头', exact: true }).click();
    await caller.getByRole('button', { name: '关闭摄像头', exact: true }).waitFor({ timeout: 8000 });
    try {
      await waitForReplacementCamera(callee, beforeClose);
    } catch (error) {
      await describeCameraControls(caller, 'reopen_video_missing_publisher');
      await describeCameraControls(callee, 'reopen_video_missing_subscriber');
      throw error;
    }
    if (switching) {
      const previous = await remoteCameraId(callee);
      const closeCamera = caller.getByRole('button', { name: '关闭摄像头', exact: true });
      const openCamera = caller.getByRole('button', { name: '开启摄像头', exact: true });
      await closeCamera.click({ timeout: 8000 });
      await openCamera.click({ timeout: 8000 });
      await closeCamera.click({ timeout: 8000 });
      await openCamera.click({ timeout: 8000 });
      await closeCamera.waitFor({ timeout: 8000 });
      await waitForReplacementCamera(callee, previous);
      console.log('rtc_windows_camera_reopen=confirmed_new_publication_after_rapid_toggle');
      await callee.getByRole('button', { name: '开启摄像头', exact: true }).click();
      await waitForVideo(caller);
    }
    if (fixture.verifyShare) await verifySharedWindow(callerApp.app, caller, callee);
    if (failoverMode) {
      await Promise.all([caller, callee].map(page => page.getByRole('button', { name: '开启麦克风', exact: true }).click()));
      await Promise.all([caller, callee].map(waitForAudio));
      if (failoverMuted) {
        await callee.getByRole('button', { name: '关闭麦克风', exact: true }).click();
        await callee.waitForFunction(() => window.rtcMediaProof.tracks
          .filter(track => track.kind === 'audio').every(track => track.readyState === 'ended'));
      }
    }
    await writeFile(path.join(exchange, 'desktop-video-decoded'), 'yes');
    await fixtureFile(exchange, 'desktop-video-authority-active');
    if (cameraEnduranceCycles) {
      assert.ok(weakLinks && Number.isInteger(cameraEnduranceCycles) && cameraEnduranceCycles <= 300);
      await verifyCameraEndurance(exchange, [callerApp, calleeApp], weakLinks, provider.udpPort, cameraEnduranceCycles);
    }
    if (weakTurnNatRebind) {
      assert.ok(weakLinks && externalTurn);
      for (const endpoint of [0, 1]) {
        await verifyWeakTurnNatRebind(exchange, [caller, callee], weakLinks, externalTurn, provider.udpPort, endpoint);
        await writeFile(path.join(exchange, `desktop-nat-rebound-${endpoint}`), 'observed');
        await fixtureFile(exchange, `desktop-nat-rebound-confirmed-${endpoint}`);
      }
    }
    if (failoverMode) await verifyMediaFailover(exchange, [caller, callee], [provider, standby]);
    if (drainMode) {
      const before = await drainSamples([caller, callee], 'video');
      const selected = await providerForPorts([provider, standby], before.map(sample => sample.port));
      assert.notEqual(selected, drainedProvider);
      if (engineRollback) assert.equal(selected, standby, 'the new call must play through Rust');
      await writeFile(path.join(exchange, 'desktop-drain-bypassed'), 'yes');
      await fixtureFile(exchange, 'desktop-drain-cleared');
      await new Promise(resolve => setTimeout(resolve, 650));
      const after = await drainSamples([caller, callee], 'video');
      assertDrainContinuity(before, after);
      assert.equal(await providerForPorts([provider, standby], after.map(sample => sample.port)), selected);
      await writeFile(path.join(exchange, 'desktop-drain-video-stable'), 'yes');
      await fixtureFile(exchange, 'desktop-drain-video-confirmed');
      console.log(`rtc_desktop_drain_alternate=${JSON.stringify({ before, after })}`);
    }
    await callee.getByRole('button', { name: '离开通话', exact: true }).click();
    for (const page of [caller, callee]) {
      await page.getByRole('region', { name: '通话控制', exact: true }).waitFor({ state:'hidden' });
      await page.waitForFunction(() => window.rtcMediaProof.tracks.every(track => track.readyState === 'ended') &&
        !document.querySelector('video[data-rtc-remote-video]'));
    }
    await writeFile(path.join(exchange, 'desktop-video-ended'), 'yes');
    console.log('rtc_windows_video=two_packed_apps,bidirectional_decoded_video,camera_unpublished_released_republished,cleanup');
  }
  if (drainMode) {
    await caller.getByRole('button', { name: '发起语音通话', exact: true }).click();
    await callee.getByRole('button', { name: '接听', exact: true }).click();
    await Promise.all([caller, callee].map(page => page.getByRole('button', { name: '开启麦克风', exact: true }).click()));
    const returned = await drainSamples([caller, callee], 'audio');
    assert.equal(await providerForPorts([provider, standby], returned.map(sample => sample.port)), drainedProvider);
    if (engineRollback) console.log('rtc_desktop_engine_rollback=go_audio,rust_video,go_audio');
    console.log(`rtc_desktop_drain_original_again=${JSON.stringify(returned)}`);
    await writeFile(path.join(exchange, 'desktop-drain-returned'), 'yes');
    await fixtureFile(exchange, 'desktop-drain-return-confirmed');
    await callee.getByRole('button', { name: '离开通话', exact: true }).click();
    for (const page of [caller, callee]) {
      await page.getByRole('region', { name: '通话控制', exact: true }).waitFor({ state: 'hidden' });
      await page.waitForFunction(() => window.rtcMediaProof.tracks.every(track => track.readyState === 'ended') &&
        !document.querySelector('audio[data-rtc-remote-audio]'));
    }
    await writeFile(path.join(exchange, 'desktop-drain-done'), 'yes');
  }
});
