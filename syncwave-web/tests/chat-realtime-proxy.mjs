import http from 'node:http';
import crypto from 'node:crypto';

const WS_GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
const WS_SUBPROTOCOL = 'syncwave.ws.v5';

function encodeFrame(opcode, payload) {
  const body = Buffer.isBuffer(payload) ? payload : Buffer.from(String(payload), 'utf8');
  let header;
  if (body.length <= 125) {
    header = Buffer.from([0x80 | opcode, body.length]);
  } else if (body.length <= 65535) {
    header = Buffer.alloc(4);
    header[0] = 0x80 | opcode;
    header[1] = 126;
    header.writeUInt16BE(body.length, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x80 | opcode;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(body.length), 2);
  }
  return Buffer.concat([header, body]);
}

function parseClientFrames(state) {
  const frames = [];
  while (state.buffer.length >= 2) {
    const first = state.buffer[0];
    const second = state.buffer[1];
    const opcode = first & 0x0f;
    const masked = (second & 0x80) !== 0;
    let length = second & 0x7f;
    let offset = 2;
    if (length === 126) {
      if (state.buffer.length < 4) break;
      length = state.buffer.readUInt16BE(2);
      offset = 4;
    } else if (length === 127) {
      if (state.buffer.length < 10) break;
      length = Number(state.buffer.readBigUInt64BE(2));
      offset = 10;
    }
    const maskLength = masked ? 4 : 0;
    if (state.buffer.length < offset + maskLength + length) break;
    let mask = null;
    if (masked) {
      mask = state.buffer.subarray(offset, offset + 4);
      offset += 4;
    }
    const payload = Buffer.from(state.buffer.subarray(offset, offset + length));
    if (mask) for (let index = 0; index < payload.length; index += 1) payload[index] ^= mask[index % 4];
    state.buffer = state.buffer.subarray(offset + length);
    frames.push({ opcode, payload });
  }
  return frames;
}

export async function startRealtimeProxy({ upstream }) {
  const upstreamUrl = new URL(upstream);
  const syncRequests = [];
  const sockets = new Set();
  const active = new Set();
  let dropRoomIds = new Set();
  let blockSync = false;
  let wsOpenedAt = null;
  let holdNextSync = null;
  let holdCreated = null;

  const server = http.createServer((request, response) => {
    const isSync = request.url?.startsWith('/v1/sync') ?? false;
    const record = isSync ? { at: Date.now(), url: request.url, status: null } : null;
    if (record) syncRequests.push(record);
    if (isSync && blockSync) {
      if (record) record.status = 503;
      response.writeHead(503, { 'content-type': 'application/json' });
      response.end(JSON.stringify({
        error: { code: 'dependency_unavailable', message: 'controlled sync failure', request_id: 'test' },
      }));
      return;
    }
    const forwarded = http.request({
      hostname: upstreamUrl.hostname,
      port: upstreamUrl.port,
      method: request.method,
      path: request.url,
      headers: { ...request.headers, host: upstreamUrl.host },
    }, upstreamResponse => {
      if (record) record.status = upstreamResponse.statusCode ?? null;
      if (isSync && holdNextSync) {
        const hold = holdNextSync;
        holdNextSync = null;
        const chunks = [];
        upstreamResponse.on('data', chunk => chunks.push(chunk));
        upstreamResponse.on('end', () => {
          const body = Buffer.concat(chunks);
          hold.resolve();
          hold.release.then(() => {
            if (response.destroyed) return;
            response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
            response.end(body);
          }).catch(() => {
            if (!response.destroyed) response.destroy();
          });
        });
        return;
      }
      response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
      upstreamResponse.pipe(response);
    });
    forwarded.on('error', () => {
      if (!response.headersSent) response.writeHead(502);
      response.end();
    });
    request.pipe(forwarded);
  });
  server.on('connection', socket => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
  });
  server.on('upgrade', (request, socket, head) => {
    if (!request.url?.startsWith('/ws')) {
      socket.destroy();
      return;
    }
    if (request.headers['sec-websocket-protocol'] !== WS_SUBPROTOCOL) {
      const body = JSON.stringify({
        error: { code: 'unsupported_protocol', message: 'WebSocket subprotocol not supported', request_id: 'test' },
      });
      socket.write([
        'HTTP/1.1 400 Bad Request',
        'Content-Type: application/json',
        `Content-Length: ${Buffer.byteLength(body)}`,
        'Connection: close',
        '',
        body,
      ].join('\r\n'));
      socket.end();
      return;
    }
    const key = request.headers['sec-websocket-key'];
    if (typeof key !== 'string') {
      socket.destroy();
      return;
    }
    const accept = crypto.createHash('sha1').update(key + WS_GUID).digest('base64');
    socket.write([
      'HTTP/1.1 101 Switching Protocols',
      'Upgrade: websocket',
      'Connection: Upgrade',
      `Sec-WebSocket-Accept: ${accept}`,
      `Sec-WebSocket-Protocol: ${WS_SUBPROTOCOL}`,
      '',
      '',
    ].join('\r\n'));
    const upstreamSocket = new WebSocket(`ws://${upstreamUrl.host}${request.url}`, [WS_SUBPROTOCOL]);
    const state = { buffer: head, open: false, closed: false };
    active.add(socket);
    const closeClient = (code = 1000, reason = '') => {
      if (state.closed) return;
      state.closed = true;
      const payload = Buffer.alloc(2 + Buffer.byteLength(reason, 'utf8'));
      payload.writeUInt16BE(code, 0);
      payload.write(reason, 2);
      try { socket.write(encodeFrame(0x8, payload)); } catch { /* socket already gone */ }
      try { socket.end(); } catch { /* socket already gone */ }
      try { upstreamSocket.close(code, reason); } catch { /* upstream already gone */ }
      active.delete(socket);
    };
    const handleClientFrames = () => {
      for (const frame of parseClientFrames(state)) {
        if (frame.opcode === 0x8) {
          let code = 1000;
          if (frame.payload.length >= 2) code = frame.payload.readUInt16BE(0);
          closeClient(code, '');
        } else if (frame.opcode === 0x9) {
          try { socket.write(encodeFrame(0xA, frame.payload)); } catch { /* socket already gone */ }
        } else if (frame.opcode === 0x1 && state.open) {
          try { upstreamSocket.send(frame.payload.toString('utf8')); } catch { /* upstream already gone */ }
        }
      }
    };
    socket.on('data', chunk => {
      if (state.closed) return;
      state.buffer = Buffer.concat([state.buffer, chunk]);
      handleClientFrames();
    });
    socket.on('close', () => {
      active.delete(socket);
      state.closed = true;
      try { upstreamSocket.close(); } catch { /* upstream already gone */ }
    });
    socket.on('error', () => { socket.destroy(); });
    upstreamSocket.addEventListener('open', () => {
      state.open = true;
      wsOpenedAt = Date.now();
    });
    upstreamSocket.addEventListener('message', event => {
      if (state.closed) return;
      const raw = event.data;
      if (typeof raw !== 'string') {
        try { socket.write(encodeFrame(0x2, Buffer.from(raw))); } catch { /* socket already gone */ }
        return;
      }
      if (dropRoomIds.size > 0 || holdCreated) {
        try {
          const frame = JSON.parse(raw);
          if (frame?.type === 'message.created' && dropRoomIds.has(frame.data?.room_id)) return;
          if (holdCreated && frame?.type === 'message.created' && frame.data?.room_id === holdCreated.roomId &&
              frame.data.content === holdCreated.content) {
            const hold = holdCreated;
            clearTimeout(hold.timeout);
            hold.observed.resolve(frame);
            void hold.released.promise.then(() => {
              if (!state.closed && !socket.destroyed) socket.write(encodeFrame(0x1, raw));
            });
            return;
          }
        } catch { /* forward non-JSON frames */ }
      }
      try { socket.write(encodeFrame(0x1, raw)); } catch { /* socket already gone */ }
    });
    upstreamSocket.addEventListener('close', event => {
      closeClient(event.code ?? 1000, event.reason ?? '');
    });
    upstreamSocket.addEventListener('error', () => {
      closeClient(1011, 'upstream error');
    });
    handleClientFrames();
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    syncRequests,
    get wsOpenedAt() { return wsOpenedAt; },
    setDropRoom(roomId) { dropRoomIds = new Set(roomId ? [roomId] : []); },
    setDropRooms(roomIds) { dropRoomIds = new Set(roomIds); },
    setBlockSync(value) { blockSync = Boolean(value); },
    gateCreated(roomId, content) {
      if (holdCreated) throw new Error('A created frame gate is already active');
      const observed = Promise.withResolvers();
      const released = Promise.withResolvers();
      const timeout = setTimeout(() => observed.reject(new Error('No matching Gateway created frame')), 20000);
      const hold = { roomId, content, observed, released, timeout };
      holdCreated = hold;
      return {
        observed: observed.promise,
        release() {
          clearTimeout(timeout);
          if (holdCreated === hold) holdCreated = null;
          released.resolve();
        },
      };
    },
    holdNextSyncResponse() {
      let observedResolve;
      let releaseResolve;
      const observed = new Promise(resolve => { observedResolve = resolve; });
      const released = new Promise(resolve => { releaseResolve = resolve; });
      holdNextSync = { resolve: observedResolve, release: released };
      return { observed, release: () => releaseResolve() };
    },
    async close() {
      for (const socket of active) socket.destroy();
      for (const socket of sockets) socket.destroy();
      await new Promise(resolve => server.close(resolve));
    },
  };
}
