import { weakTurnObservation } from './weak-turn-link.mjs';

export async function startWeakTurnSetupTrace(app, page, signalOrigin) {
  await app.evaluate(() => {
    const { channel } = process.getBuiltinModule('node:diagnostics_channel');
    const pending = new WeakMap();
    const traces = [];
    function operation(request) {
      if (typeof request.path !== 'string') return null;
      const route = request.path.split('?')[0];
      if (request.method === 'POST' && route === '/v1/auth/refresh') return 'refresh';
      if (request.method === 'POST' && /^\/v1\/rooms\/\d+\/calls$/.test(route)) return 'start';
      const match = /^\/v1\/calls\/\d+(?:\/(accept|media-authorization))?$/.exec(route);
      if (request.method === 'GET' && match && !match[1]) return 'read';
      if (request.method === 'POST' && match?.[1]) return match[1];
      return null;
    }
    channel('http.client.request.start').subscribe(({ request }) => {
      const kind = operation(request);
      if (kind && traces.length < 64) pending.set(request, { kind, start: Date.now() });
    });
    channel('http.client.response.finish').subscribe(({ request, response }) => {
      const timing = pending.get(request);
      if (timing && traces.length < 64) traces.push({ ...timing, end: Date.now(), status: response.statusCode });
    });
    globalThis.syncwaveWeakCallHttpTrace = traces;
  });
  const signal = [];
  page.on('websocket', socket => {
    if (new URL(socket.url()).origin !== signalOrigin || signal.length >= 16) return;
    const entry = { start: Date.now() };
    signal.push(entry);
    socket.on('framesent', () => { entry.firstSent ??= Date.now(); });
    socket.on('framereceived', () => { entry.firstReceived ??= Date.now(); });
    socket.on('socketerror', message => {
      const networkCode = message.match(/\bERR_[A-Z_]+\b/)?.[0];
      const httpStatus = message.match(/Unexpected response code:\s*([1-5][0-9]{2})\b/i)?.[1];
      entry.error = networkCode ?? (httpStatus ? `http-${httpStatus}` : 'socket-error');
    });
    socket.on('close', () => { entry.close = Date.now(); });
  });
  return {
    read: async () => {
      const setup = await page.evaluate(() => ({ peers: window.rtcMediaProof.setupTrace, ui: window.rtcMediaProof.uiTrace,
        capture: window.rtcMediaProof.captureEvents.filter(event => typeof event.at === 'number') }));
      return { http: await app.evaluate(() => globalThis.syncwaveWeakCallHttpTrace), signal, ...setup };
    },
    mediaState: () => page.evaluate(async () => {
      const proof = window.rtcMediaProof;
      const peers = [];
      for (const peer of proof.connections) {
        if (peer.connectionState === 'closed') continue;
        const tracks = [...(await peer.getStats()).values()].filter(stat => stat.kind === 'video' &&
          (stat.type === 'outbound-rtp' || stat.type === 'inbound-rtp')).map(stat => ({
          type: stat.type, framesEncoded: stat.framesEncoded ?? null, framesDecoded: stat.framesDecoded ?? null,
          packetsSent: stat.packetsSent ?? null, packetsReceived: stat.packetsReceived ?? null,
        }));
        peers.push({ connection: peer.connectionState, ice: peer.iceConnectionState, tracks });
      }
      return {
        cameras: proof.tracks.filter(track => track.kind === 'video').map(track =>
          ({ state: track.readyState, enabled: track.enabled, muted: track.muted })),
        outputs: [...document.querySelectorAll('video[data-rtc-remote-video]')].map(video =>
          ({ width: video.videoWidth, time: video.currentTime, paused: video.paused })),
        peers,
      };
    }),
    reset: async () => {
      signal.length = 0;
      await app.evaluate(() => { globalThis.syncwaveWeakCallHttpTrace.length = 0; });
      await page.evaluate(() => {
        const proof = window.rtcMediaProof;
        // Keep any live objects visible to later verification. Release old diagnostic references.
        for (let index = proof.connections.length - 1; index >= 0; index--) {
          if (proof.connections[index].connectionState === 'closed') proof.connections.splice(index, 1);
        }
        for (let index = proof.tracks.length - 1; index >= 0; index--) {
          if (proof.tracks[index].readyState === 'ended') proof.tracks.splice(index, 1);
        }
        for (const events of [proof.setupTrace, proof.uiTrace, proof.captureEvents, proof.relayAttempts, proof.relayIceErrors]) events.length = 0;
      });
    },
  };
}

export async function recordWeakTurnSetup(exchange, kind, anchor, desktops, links) {
  const endpoints = await Promise.all(desktops.map(desktop => desktop.readSetupTrace.read()));
  await weakTurnObservation(exchange, { kind: `${kind}-setup`, anchor, endpoints,
    turnWire: links.map(link => link.wireTrace()) });
}

export async function warmIsolatedDesktopPeer(app, fixtureFile) {
  return app.evaluate(async ({ BrowserWindow }, file) => {
    const foregroundPid = BrowserWindow.getAllWindows()[0].webContents.getOSProcessId();
    const auxiliary = new BrowserWindow({ show: false, webPreferences: {
      sandbox: true, contextIsolation: true, nodeIntegration: false, webSecurity: true,
    } });
    try {
      await auxiliary.loadFile(file);
      const auxiliaryPid = auxiliary.webContents.getOSProcessId();
      const timing = await auxiliary.webContents.executeJavaScript(`(() => {
        const start = Date.now();
        const peer = new RTCPeerConnection({ iceServers: [] });
        const ready = Date.now();
        const gathered = peer.iceGatheringState;
        peer.close();
        return { start, ready, gathered };
      })()`);
      return { ...timing, foregroundPid, auxiliaryPid };
    } finally { auxiliary.destroy(); }
  }, fixtureFile);
}
