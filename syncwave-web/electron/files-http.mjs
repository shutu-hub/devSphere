import http from 'node:http';
import fs from 'node:fs';

function requestError(reason) {
  return reason === 'timeout' ? { error: 'timeout' } : reason === 'cancelled' ? { error: 'cancelled' } : { error: 'network_error' };
}

// Streams one local file as the raw POST /v1/files body. No retries, redirects,
// multipart or buffering of the file in memory.
export function uploadFileRequest({
  endpoint,
  token,
  purpose,
  filename,
  filePath,
  contentLength,
  signal,
  onProgress,
  idleTimeoutMs = 30000,
  totalTimeoutMs = 10 * 60 * 1000,
}) {
  return new Promise(resolve => {
    let settled = false;
    let responded = false;
    let uploaded = 0;
    let responseBytes = 0;
    let lastProgress = 0;
    const responseChunks = [];
    let totalTimer;
    let idleTimer;
    let request;
    let readStream;

    const cleanup = () => {
      clearTimeout(totalTimer);
      clearTimeout(idleTimer);
      signal?.removeEventListener('abort', onAbort);
      try { readStream?.destroy(); } catch { /* best effort */ }
      try { request?.destroy(); } catch { /* best effort */ }
    };
    const finish = result => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(result);
    };
    const abort = reason => finish(requestError(reason));
    const onAbort = () => abort('cancelled');
    const resetIdle = () => {
      clearTimeout(idleTimer);
      idleTimer = setTimeout(() => abort('timeout'), idleTimeoutMs);
    };
    if (signal?.aborted) {
      finish({ error: 'cancelled' });
      return;
    }
    signal?.addEventListener('abort', onAbort, { once: true });
    totalTimer = setTimeout(() => abort('timeout'), totalTimeoutMs);
    const headers = {
      Authorization: `Bearer ${token}`,
      'X-Syncwave-Purpose': purpose,
      'X-Syncwave-Filename': encodeURIComponent(filename),
      'Content-Length': String(contentLength),
      Accept: 'application/json',
    };
    request = http.request(`${endpoint}/v1/files`, { method: 'POST', headers, agent: false }, response => {
      responded = true;
      const status = response.statusCode ?? 0;
      if (status < 200 || status >= 300) {
        // Stop sending remaining bytes when the server has already rejected the
        // request, but still read its bounded JSON error envelope.
        try { readStream?.destroy(); } catch { /* best effort */ }
      }
      resetIdle();
      response.on('data', chunk => {
        responseBytes += chunk.length;
        if (responseBytes > 64 * 1024) {
          abort('response_too_large');
          return;
        }
        responseChunks.push(chunk);
        resetIdle();
      });
      response.on('end', () => finish({ status, text: Buffer.concat(responseChunks).toString('utf8') }));
      response.on('error', () => {
        if (!responded) abort('network_error');
        else finish({ error: 'network_error' });
      });
    });
    request.on('error', () => {
      if (!responded) abort('network_error');
    });
    readStream = fs.createReadStream(filePath);
    readStream.on('data', chunk => {
      uploaded += chunk.length;
      const now = Date.now();
      if (now - lastProgress >= 100) {
        lastProgress = now;
        onProgress?.(uploaded, contentLength);
      }
      resetIdle();
    });
    readStream.on('end', () => {
      if (!settled) onProgress?.(uploaded, contentLength);
      resetIdle();
    });
    readStream.on('error', () => {
      if (!responded) abort('network_error');
    });
    readStream.pipe(request);
    resetIdle();
  });
}

// One bounded authenticated Files read. Returns the raw error conversation so
// the caller can distinguish unauthorized/file_grant_expired/file_not_found.
export function readFileBuffer({
  endpoint,
  path,
  token,
  grant,
  signal,
  maxBytes,
  idleTimeoutMs = 30000,
  totalTimeoutMs = 120000,
}) {
  return new Promise(resolve => {
    let settled = false;
    let responseReceived = false;
    let bytes = 0;
    const chunks = [];
    let totalTimer;
    let idleTimer;
    let request;

    const cleanup = () => {
      clearTimeout(totalTimer);
      clearTimeout(idleTimer);
      signal?.removeEventListener('abort', onAbort);
      try { request?.destroy(); } catch { /* best effort */ }
    };
    const finish = result => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(result);
    };
    const abort = reason => finish(requestError(reason));
    const onAbort = () => abort('cancelled');
    const resetIdle = () => {
      clearTimeout(idleTimer);
      idleTimer = setTimeout(() => abort('timeout'), idleTimeoutMs);
    };
    if (signal?.aborted) {
      finish({ error: 'cancelled' });
      return;
    }
    signal?.addEventListener('abort', onAbort, { once: true });
    totalTimer = setTimeout(() => abort('timeout'), totalTimeoutMs);
    const headers = { Authorization: `Bearer ${token}`, Accept: '*/*' };
    if (grant) headers['X-Syncwave-File-Grant'] = grant;
    request = http.request(`${endpoint}${path}`, { method: 'GET', headers, agent: false }, response => {
      responseReceived = true;
      const status = response.statusCode ?? 0;
      const contentType = typeof response.headers['content-type'] === 'string'
        ? response.headers['content-type'] : '';
      if (status !== 200) {
        const errorChunks = [];
        let errorBytes = 0;
        response.on('data', chunk => {
          errorBytes += chunk.length;
          if (errorBytes > 64 * 1024) {
            abort('response_too_large');
            return;
          }
          errorChunks.push(chunk);
          resetIdle();
        });
        response.on('end', () => finish({
          status,
          text: Buffer.concat(errorChunks).toString('utf8'),
        }));
        response.on('error', () => finish({ error: 'network_error' }));
        resetIdle();
        return;
      }
      resetIdle();
      response.on('data', chunk => {
        bytes += chunk.length;
        if (bytes > maxBytes) {
          finish({ error: 'too_large' });
          return;
        }
        chunks.push(chunk);
        resetIdle();
      });
      response.on('end', () => finish({
        status: 200,
        contentType,
        bytes: Buffer.concat(chunks),
      }));
      response.on('error', () => finish({ error: 'network_error' }));
    });
    request.on('error', () => {
      if (!responseReceived) abort('network_error');
    });
    request.end();
  });
}

// Streams an authorized Files response into a caller-owned temporary path.
// A non-200 response is returned as JSON text and creates no file.
export function readFileToPath({
  endpoint,
  path,
  token,
  grant,
  signal,
  destination,
  maxBytes,
  idleTimeoutMs = 30000,
  totalTimeoutMs = 10 * 60 * 1000,
}) {
  return new Promise(resolve => {
    let settled = false;
    let responseReceived = false;
    let bytes = 0;
    let totalTimer;
    let idleTimer;
    let request;
    let writeStream;

    const cleanup = () => {
      clearTimeout(totalTimer);
      clearTimeout(idleTimer);
      signal?.removeEventListener('abort', onAbort);
      try { writeStream?.destroy(); } catch { /* best effort */ }
      try { request?.destroy(); } catch { /* best effort */ }
    };
    const finish = result => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(result);
    };
    const abort = reason => finish(requestError(reason));
    const onAbort = () => abort('cancelled');
    const resetIdle = () => {
      clearTimeout(idleTimer);
      idleTimer = setTimeout(() => abort('timeout'), idleTimeoutMs);
    };
    if (signal?.aborted) {
      finish({ error: 'cancelled' });
      return;
    }
    signal?.addEventListener('abort', onAbort, { once: true });
    totalTimer = setTimeout(() => abort('timeout'), totalTimeoutMs);
    const headers = { Authorization: `Bearer ${token}`, Accept: '*/*' };
    if (grant) headers['X-Syncwave-File-Grant'] = grant;
    request = http.request(`${endpoint}${path}`, { method: 'GET', headers, agent: false }, response => {
      responseReceived = true;
      const status = response.statusCode ?? 0;
      if (status !== 200) {
        const errorChunks = [];
        let errorBytes = 0;
        response.on('data', chunk => {
          errorBytes += chunk.length;
          if (errorBytes > 64 * 1024) {
            abort('response_too_large');
            return;
          }
          errorChunks.push(chunk);
          resetIdle();
        });
        response.on('end', () => finish({ status, text: Buffer.concat(errorChunks).toString('utf8') }));
        response.on('error', () => finish({ error: 'network_error' }));
        resetIdle();
        return;
      }
      let writeFinished = false;
      writeStream = fs.createWriteStream(destination, { flags: 'wx' });
      writeStream.on('error', () => {
        try { response.destroy(); } catch { /* best effort */ }
        finish({ error: 'write_failed' });
      });
      response.on('data', chunk => {
        bytes += chunk.length;
        if (bytes > maxBytes) {
          try { response.destroy(); } catch { /* best effort */ }
          try { writeStream.destroy(); } catch { /* best effort */ }
          finish({ error: 'too_large' });
          return;
        }
        resetIdle();
      });
      response.on('error', () => finish({ error: 'network_error' }));
      writeStream.on('finish', () => { writeFinished = true; });
      writeStream.on('close', () => {
        if (writeFinished) finish({ status: 200, size: bytes });
      });
      response.pipe(writeStream);
      resetIdle();
    });
    request.on('error', () => {
      if (!responseReceived) abort('network_error');
    });
    request.end();
  });
}
