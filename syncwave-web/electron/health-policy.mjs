import http from 'node:http';

export const serviceIds = Object.freeze(['identity', 'collaboration', 'realtime', 'social']);
export const defaultEndpoints = Object.freeze({
  identity: 'http://127.0.0.1:17001',
  collaboration: 'http://127.0.0.1:17002',
  realtime: 'http://127.0.0.1:17003',
  social: 'http://127.0.0.1:17006',
});
const expectedChecks = Object.freeze({
  identity: { postgres: true, redis: false },
  collaboration: { postgres: true, nats: false },
  realtime: { redis: true, nats: true },
  social: { postgres: true },
});

export function isServiceId(value) {
  return typeof value === 'string' && serviceIds.includes(value);
}

// Process-owned configuration only. Renderer never chooses an address or path.
export function endpointsFromEnv(env) {
  return Object.freeze(Object.fromEntries(serviceIds.map(id => {
    const value = env[`SYNCWAVE_${id.toUpperCase()}_ENDPOINT`] ?? defaultEndpoints[id];
    const url = new URL(value);
    if (url.protocol !== 'http:' || url.hostname !== '127.0.0.1' || url.username || url.password ||
        url.pathname !== '/' || url.search || url.hash || !url.port || Number(url.port) < 1024) {
      throw new Error(`Invalid loopback endpoint for ${id}`);
    }
    return [id, url.origin];
  })));
}

export function parseHealth(statusCode, text, serviceId) {
  if (statusCode !== 200 && statusCode !== 503) {
    return { status: 'unavailable', reason: 'http_error', checks: {}, httpStatus: statusCode };
  }
  try {
    const data = JSON.parse(text);
    if (data.service !== serviceId || !['ok', 'degraded', 'unavailable'].includes(data.status) ||
        !data.checks || typeof data.checks !== 'object' || Array.isArray(data.checks)) throw new Error('schema');
    const expected = expectedChecks[serviceId];
    if (!expected || Object.keys(data.checks).length !== Object.keys(expected).length) throw new Error('schema');
    const checks = {};
    for (const [key, check] of Object.entries(data.checks)) {
      if (!Object.hasOwn(expected, key) || !check || check.required !== expected[key] ||
          !['ok', 'unavailable', 'timeout'].includes(check.status) || typeof check.required !== 'boolean') {
        throw new Error('schema');
      }
      checks[key] = { status: check.status, required: check.required };
    }
    const failed = Object.values(checks).filter(check => check.status !== 'ok');
    const requiredFailed = failed.some(check => check.required);
    if (Object.keys(checks).length === 0 || (statusCode === 200 && requiredFailed) ||
        (data.status === 'ok' && failed.length) || (data.status === 'degraded' && !failed.length) ||
        (statusCode === 503 && data.status !== 'unavailable') ||
        (statusCode === 200 && data.status === 'unavailable')) throw new Error('schema');
    return { status: data.status, reason: statusCode === 503 ? 'not_ready' : 'response', checks, httpStatus: statusCode };
  } catch {
    return { status: 'unavailable', reason: 'invalid_response', checks: {}, httpStatus: statusCode };
  }
}

// One operation = one HTTP request; no redirects, retries or unbounded response buffers.
export function requestHealth(endpoint, serviceId, signal, deadlineMs = 2000) {
  return new Promise(resolve => {
    let finished = false;
    let request;
    const complete = result => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
      resolve({ serviceId, ...result });
    };
    const stop = reason => {
      complete({ status: 'unavailable', reason, checks: {} });
      request?.destroy();
    };
    const onAbort = () => stop('cancelled');
    const timer = setTimeout(() => stop('timeout'), deadlineMs);
    if (signal?.aborted) { stop('cancelled'); return; }
    signal?.addEventListener('abort', onAbort, { once: true });
    request = http.get(`${endpoint}/health/ready`, { agent: false, headers: { Accept: 'application/json' } }, response => {
      let text = '';
      let bytes = 0;
      response.on('data', chunk => {
        bytes += chunk.length;
        if (bytes > 16384) { stop('invalid_response'); return; }
        text += chunk.toString('utf8');
      });
      response.on('end', () => complete(parseHealth(response.statusCode, text, serviceId)));
      response.on('error', () => stop('network_error'));
    });
    request.on('error', () => stop('network_error'));
  });
}
