import http from 'node:http';

function messagesRequestKind(method, query) {
  if (method === 'POST') return 'send';
  if (method !== 'GET' || !query.has('limit')) return null;
  if (query.has('after_change')) return 'changes';
  if (query.has('after_seq')) return 'gap';
  if (query.has('before_seq')) return 'older';
  return 'history';
}

export async function startCollaborationProxy({ upstream }) {
  const upstreamUrl = new URL(upstream);
  const sockets = new Set();
  const responseHolds = new Set();
  const requestGates = new Set();

  const server = http.createServer((request, response) => {
    const url = new URL(request.url ?? '/', 'http://127.0.0.1');
    const bySequence = request.method === 'POST' && url.pathname === '/v1/messages/by-seq';
    const kind = bySequence ? 'by-seq' : messagesRequestKind(request.method, url.searchParams);
    const requestGate = [...requestGates].find(entry =>
      entry.method === request.method && entry.pathname === url.pathname);
    const hold = [...responseHolds].find(entry => kind === entry.kind &&
      (bySequence || url.pathname === `/v1/rooms/${entry.roomId}/messages`));
    const forwarded = http.request({
      hostname: upstreamUrl.hostname,
      port: upstreamUrl.port,
      method: request.method,
      path: request.url,
      headers: { ...request.headers, host: upstreamUrl.host },
    }, upstreamResponse => {
      if (requestGate && requestGates.delete(requestGate)) {
        clearTimeout(requestGate.timeout);
        const chunks = [];
        upstreamResponse.on('data', chunk => chunks.push(chunk));
        upstreamResponse.on('end', () => {
          const body = Buffer.concat(chunks);
          requestGate.resolveObserved({ status: upstreamResponse.statusCode ?? 0, body });
          void requestGate.release.then(() => {
            if (!response.destroyed && !response.writableEnded) {
              response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
              response.end(body);
            }
          });
        });
        return;
      }
      if (!hold || !responseHolds.delete(hold)) {
        response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
        upstreamResponse.pipe(response);
        return;
      }
      const chunks = [];
      upstreamResponse.on('data', chunk => chunks.push(chunk));
      upstreamResponse.on('end', () => {
        const body = Buffer.concat(chunks);
        hold.resolve({ status: upstreamResponse.statusCode ?? 0, body: body.toString('utf8'), bytes: body.length });
        if (hold.drop) {
          response.destroy();
          return;
        }
        const deliver = () => {
          if (!response.destroyed && !response.writableEnded) {
            response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
            response.end(body, hold.onDelivered);
          }
        };
        if (hold.release) {
          void hold.release.then(deliver);
        } else {
          const timer = setTimeout(deliver, hold.delayMs);
          response.on('close', () => clearTimeout(timer));
        }
      });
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
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));

  function holdNextResponse(kind, roomId, delayMs, { drop = false, release, onDelivered } = {}) {
    if ([...responseHolds].some(hold => hold.kind === kind && hold.roomId === roomId)) {
      return Promise.reject(new Error('response hold already pending'));
    }
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        responseHolds.delete(current);
        reject(new Error(`${kind} messages request was not observed`));
      }, 15000);
      const current = {
        kind,
        roomId,
        delayMs,
        drop,
        release,
        onDelivered,
        resolve(value) {
          clearTimeout(timeout);
          resolve(value);
        },
      };
      responseHolds.add(current);
    });
  }

  function gateNextResponse(kind, roomId) {
    const gate = Promise.withResolvers();
    const delivered = Promise.withResolvers();
    const observed = holdNextResponse(kind, roomId, 0, { release: gate.promise, onDelivered: error => delivered.resolve(!error) });
    return { observed, release: gate.resolve, delivered: delivered.promise };
  }

  function gateMatchingResponse(method, pathname) {
    const release = Promise.withResolvers();
    const observed = Promise.withResolvers();
    const entry = { method, pathname, release: release.promise, resolveObserved: observed.resolve };
    entry.timeout = setTimeout(() => {
      requestGates.delete(entry);
      observed.reject(new Error(`${method} ${pathname} was not observed`));
    }, 15000);
    requestGates.add(entry);
    return { observed: observed.promise, release: release.resolve };
  }

  return {
    url: `http://127.0.0.1:${server.address().port}`,
    holdNextHistory: (roomId, delayMs) => holdNextResponse('history', roomId, delayMs),
    holdNextOlder: roomId => gateNextResponse('older', roomId),
    holdNextSend: (roomId, delayMs) => holdNextResponse('send', roomId, delayMs),
    gateNextSend: roomId => gateNextResponse('send', roomId),
    gateNextGap: roomId => gateNextResponse('gap', roomId),
    gateNextBySequence: () => gateNextResponse('by-seq', null),
    gateNextChanges: roomId => gateNextResponse('changes', roomId),
    gateMatchingResponse,
    dropNextSendAck: roomId => holdNextResponse('send', roomId, 0, { drop: true }),
    async close() {
      for (const gate of requestGates) clearTimeout(gate.timeout);
      for (const socket of sockets) socket.destroy();
      await new Promise(resolve => server.close(resolve));
    },
  };
}
