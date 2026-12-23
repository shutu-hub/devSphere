import http from 'node:http';

// One fixed operation = one bounded HTTP request. No redirects, retries,
// caller-selected endpoints or unbounded response buffers.
export function boundedJsonRequest(
  endpoint,
  method,
  path,
  token,
  body,
  signal,
  { deadlineMs = 10000, maxResponseBytes = 65536 } = {},
) {
  return new Promise(resolve => {
    let finished = false;
    let request;
    const finish = result => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
      resolve(result);
    };
    const abort = reason => {
      finish({ error: reason });
      request?.destroy();
    };
    const onAbort = () => abort('cancelled');
    const timer = setTimeout(() => abort('timeout'), deadlineMs);
    if (signal?.aborted) {
      abort('cancelled');
      return;
    }
    signal?.addEventListener('abort', onAbort, { once: true });
    const payload = body === undefined ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = { Accept: 'application/json' };
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    if (token) headers.Authorization = `Bearer ${token}`;
    request = http.request(`${endpoint}${path}`, { method, headers, agent: false }, response => {
      const chunks = [];
      let bytes = 0;
      response.on('data', chunk => {
        bytes += chunk.length;
        if (bytes > maxResponseBytes) {
          abort('response_too_large');
          return;
        }
        chunks.push(chunk);
      });
      response.on('end', () => finish({ status: response.statusCode ?? 0, text: Buffer.concat(chunks).toString('utf8') }));
      response.on('error', () => abort('network_error'));
    });
    request.on('error', () => abort('network_error'));
    if (payload) request.write(payload);
    request.end();
  });
}
