import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { gzipSync } from 'node:zlib';

const require = createRequire(import.meta.url);
const sdkRequire = createRequire(require.resolve('livekit-client'));
const { ClientInfo, JoinRequest, WrappedJoinRequest, WrappedJoinRequest_Compression } = sdkRequire('@livekit/protocol');
const phase = process.env.SYNCWAVE_RTC_PREFLIGHT_PHASE;
const endpoints = JSON.parse(process.env.SYNCWAVE_RTC_PREFLIGHT_ENDPOINTS);
const tokens = [process.env.SYNCWAVE_RTC_PREFLIGHT_FIRST, process.env.SYNCWAVE_RTC_PREFLIGHT_SECOND];
const secret = process.env.SYNCWAVE_RTC_PREFLIGHT_SIGNING_SECRET;
const chromiumExecutable = process.env.SYNCWAVE_RTC_R1_CHROMIUM;
assert.ok(Object.values(endpoints).every(value => /^http:\/\/127\.0\.0\.1:\d+$/.test(value)));
assert.ok(tokens.every(value => value && value.split('.').length === 3));
let httpCheck = 'setup';
let sdkCheck = 'inactive';
const watchdog = setTimeout(() => {
  process.stderr.write(`preflight timed out phase=${phase} http=${httpCheck} chromium=${sdkCheck}\n`, () => process.exit(1));
}, 45_000).unref();

const join = new JoinRequest({ clientInfo: new ClientInfo({ protocol: 20 }) }).toBinary();
const b64 = bytes => Buffer.from(bytes).toString('base64').replaceAll('+', '-').replaceAll('/', '_');
const wrap = (joinRequest, compression = WrappedJoinRequest_Compression.NONE) =>
  b64(new WrappedJoinRequest({ joinRequest, compression }).toBinary());
const uncompressed = { join_request: wrap(join) };
const compressed = { join_request: wrap(gzipSync(join), WrappedJoinRequest_Compression.GZIP) };
const badGzip = { join_request: wrap(Buffer.from('invalid gzip'), WrappedJoinRequest_Compression.GZIP) };
const tooLarge = { join_request: wrap(gzipSync(Buffer.alloc(1024 * 1024 + 1)), WrappedJoinRequest_Compression.GZIP) };
const metadata = { join_request: wrap(new JoinRequest({ metadata: 'not granted' }).toBinary()) };
const invalidNested = { join_request: wrap(Uint8Array.from([0x0a, 0x01, 0x0a])) };
const badSignature = jwt => {
  const [header, body, signature] = jwt.split('.');
  return `${header}.${body}.${signature[0] === 'A' ? 'B' : 'A'}${signature.slice(1)}`;
};
function signedVariant(change) {
  assert.ok(secret);
  const [header, body] = tokens[0].split('.');
  const claims = JSON.parse(Buffer.from(body, 'base64url'));
  change(claims);
  const envelope = `${header}.${Buffer.from(JSON.stringify(claims)).toString('base64url')}`;
  return `${envelope}.${createHmac('sha256', secret).update(envelope).digest('base64url')}`;
}

async function assertBrowserAdmission() {
  sdkCheck = 'loading Playwright';
  const { chromium } = await import('playwright');
  const server = createServer((_request, response) => {
    response.setHeader('Content-Type', 'text/html; charset=utf-8');
    response.end('<!doctype html><title>SFU preflight fixture</title>');
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  let browser;
  try {
    sdkCheck = 'launching Chromium';
    browser = await chromium.launch({ executablePath: chromiumExecutable, timeout: 10000 });
    sdkCheck = 'loading the SDK fixture';
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.addScriptTag({ path: require.resolve('livekit-client') });
    const observed = [];
    page.on('response', response => {
      const url = new URL(response.url());
      if (url.pathname.endsWith('/validate')) observed.push({ origin: url.origin, path: url.pathname, status: response.status() });
    });
    const { exp } = JSON.parse(Buffer.from(tokens[0].split('.')[1], 'base64url'));
    for (const target of ['goB', 'rustB']) {
      const origin = endpoints[target];
      for (const singlePeerConnection of [false, true]) {
        sdkCheck = `${target} singlePeerConnection=${singlePeerConnection}`;
        const remainingMs = exp * 1000 - Date.now();
        assert.ok(remainingMs > 0, 'authority grant expired before the SDK wrong-node check');
        const before = observed.length;
        const rejected = await page.evaluate(async ({ origin, token, singlePeerConnection }) => {
          const { Room, ConnectionErrorReason } = window.LivekitClient;
          const room = new Room({ singlePeerConnection });
          try {
            await room.connect(origin.replace('http:', 'ws:'), token, { websocketTimeout: 5000 });
            return false;
          } catch (error) {
            return error.reason === ConnectionErrorReason.NotAllowed;
          } finally {
            await room.disconnect();
          }
        }, { origin, token: tokens[0], singlePeerConnection });
        assert.equal(rejected, true, 'official SDK must report admission rejected');
        assert.deepEqual(observed.slice(before), [{ origin, path: singlePeerConnection ? '/rtc/v1/validate' : '/rtc/validate', status: 403 }],
          `wrong-node status with ${remainingMs} ms remaining at SDK connect`);
      }
    }
    console.log(`R1_PREFLIGHT officialSdk=${observed.length} deniedStatus=403 chromium=${browser.version()}`);
  } finally {
    sdkCheck = 'closing the browser fixture';
    try {
      await browser?.close();
    } finally {
      server.closeAllConnections();
      await new Promise(resolve => server.close(resolve));
      sdkCheck = 'finished';
    }
  }
}

let count = 0;
let differences = 0;
async function compare(label, path, query, expected, { token, wrong = false, malformedHeader = false, method = 'GET' } = {}) {
  const hosts = wrong ? [endpoints.goB, endpoints.rustB] : [endpoints.goA, endpoints.rustA];
  const headers = malformedHeader ? { Authorization: 'Basic fixture' } : token ? { Authorization: `Bearer ${token}` } : {};
  const suffix = new URLSearchParams(query).toString();
  for (const [kind, host] of hosts.entries()) {
    httpCheck = `${label}/${kind === 0 ? 'go' : 'rust'}`;
    const response = await fetch(`${host}${path}${suffix ? `?${suffix}` : ''}`, {
      method, headers, signal: AbortSignal.timeout(4000),
    }).catch(error => {
      throw Error(`preflight ${phase}/${httpCheck} request failed: ${error.name}`);
    });
    const status = Array.isArray(expected) ? expected[kind] : expected;
    assert.equal(response.status, status, `${phase}/${label}/${kind === 0 ? 'go' : 'rust'}`);
    const body = await response.text();
    if (status === 200) assert.equal(body.trim(), 'success', label);
    if (method === 'GET' && path.endsWith('/validate')) assert.equal(response.headers.get('access-control-allow-origin'), '*', label);
    count++;
  }
  if (Array.isArray(expected) && expected[0] !== expected[1]) differences++;
}

// Start the browser inside the same grant lifetime while the HTTP comparisons run.
const sdkAdmission = phase === 'initial' && chromiumExecutable ? Promise.allSettled([assertBrowserAdmission()]) : [];
for (const [base, good] of [['/rtc', {}], ['/rtc/v1', uncompressed]]) {
  const path = `${base}/validate`;
  if (phase === 'initial') {
    for (const token of tokens) {
      await compare(`${base}/authorized-seat`, path, good, 200, { token });
      await compare(`${base}/wrong-node`, path, good, 403, { token, wrong: true });
    }
    await compare(`${base}/query-token`, path, { ...good, access_token: tokens[0] }, 200);
    await compare(`${base}/signed-room-priority`, path, { ...good, room: 'different' }, 200, { token: tokens[0] });
    await compare(`${base}/missing-token`, path, good, 401);
    await compare(`${base}/bad-signature`, path, good, 401, { token: badSignature(tokens[0]) });
    await compare(`${base}/expired`, path, good, 401, { token: signedVariant(claims => { claims.nbf = 1; claims.exp = 2; }) });
    await compare(`${base}/future-not-before`, path, good, 401, { token: signedVariant(claims => {
      claims.nbf = Math.floor(Date.now() / 1000) + 120;
      claims.exp = claims.nbf + 30;
    }) });
    await compare(`${base}/clock-leeway-future`, path, good, [200, 401], { token: signedVariant(claims => {
      claims.nbf = Math.floor(Date.now() / 1000) + 20;
      claims.exp = claims.nbf + 30;
    }) });
    await compare(`${base}/clock-leeway-expired`, path, good, [200, 401], { token: signedVariant(claims => {
      claims.exp = Math.floor(Date.now() / 1000) - 10;
      claims.nbf = claims.exp - 30;
    }) });
    await compare(`${base}/wrong-room-generation`, path, good, 403, { token: signedVariant(claims => {
      claims.video.room = `${claims.video.room.slice(0, claims.video.room.lastIndexOf('_'))}_2`;
    }) });
    await compare(`${base}/wrong-seat-generation`, path, good, 403, { token: signedVariant(claims => {
      claims.sub = `${claims.sub.slice(0, claims.sub.lastIndexOf('_'))}_2`;
    }) });
    await compare(`${base}/header-priority`, path, { ...good, access_token: tokens[0] }, 401, { malformedHeader: true });
    await compare(`${base}/gzip`, path, compressed, 200, { token: tokens[0] });
    await compare(`${base}/bad-gzip`, path, badGzip, 400, { token: tokens[0] });
    await compare(`${base}/over-limit-gzip`, path, tooLarge, 400, { token: tokens[0] });
    await compare(`${base}/truncated-nested-message`, path, invalidNested, 400, { token: tokens[0] });
    await compare(`${base}/malformed-base64`, path, { join_request: 'invalid!' }, 400, { token: tokens[0] });
    await compare(`${base}/metadata-permission`, path, metadata, 401, { token: tokens[0] });
    await compare(`${base}/ordinary-http`, base, good, 404, { token: tokens[0] });
    await compare(`${base}/head-not-exposed`, path, good, 404, { token: tokens[0], method: 'HEAD' });
  } else if (phase === 'revoked') {
    await compare(`${base}/revoked`, path, good, 403, { token: tokens[0] });
    await compare(`${base}/remaining-seat`, path, good, 200, { token: tokens[1] });
  } else if (phase === 'outage') {
    await compare(`${base}/authority-outage`, path, good, 503, { token: tokens[1] });
  } else {
    throw Error('unexpected preflight phase');
  }
}

if (phase === 'initial') {
  await compare('missing-v1-envelope', '/rtc/v1/validate', {}, 400, { token: tokens[0] });
  await compare('legacy-publish-suffix', '/rtc/validate', { publish: 'suffix' }, 400, { token: tokens[0] });
  await compare('legacy-invalid-attributes', '/rtc/validate', { attributes: 'invalid!' }, 400, { token: tokens[0] });
  await compare('legacy-grant-restricted-attributes', '/rtc/validate', { attributes: b64(Buffer.from('{"name":"fixture"}')) },
    401, { token: tokens[0] });
  httpCheck = 'finished';
  const [browser] = await sdkAdmission;
  if (browser?.status === 'rejected') throw browser.reason;
}
console.log(`R1_PREFLIGHT phase=${phase} checkedRequests=${count} recordedDifferences=${differences} engines=go,rust`);
clearTimeout(watchdog);
