// S5 dependency failure: Identity/Collaboration outages must produce explicit
// 503 responses, never an empty sync page or a fabricated token.
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const identityContainer = 'syncwave-s1-identity-app';
const collaborationContainer = 'syncwave-s1-collaboration-app';
const password = 'correct horse battery';
const username = `dep${crypto.randomBytes(8).toString('hex')}`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function docker(...args) {
  return execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', ...args], {
    encoding: 'utf8',
  });
}

async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(10_000),
  });
  const text = await response.text();
  let json = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  return { status: response.status, json, text };
}

async function waitReady(port, timeoutMs = 20_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/health/ready`, {
        signal: AbortSignal.timeout(1000),
      });
      if (response.status === 200) return;
    } catch {
      // dependency restarting
    }
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(`dependency on ${port} did not become ready`);
}

const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
  username,
  password,
});
assert(registered.status === 201, `register failed ${registered.status}`);
const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
  username,
  password,
  device: { name: 'S5 dependencies', platform: 'test' },
});
assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
const token = loggedIn.json.access_token;
const baseline = await request(gatewayBase, 'GET', '/v1/sync', token);
assert(baseline.status === 200, `baseline sync failed ${baseline.status}`);

let identityOutage;
let collaborationOutage;
try {
  docker('stop', identityContainer);
  const identityDown = await request(gatewayBase, 'GET', '/v1/sync', token);
  identityOutage = {
    status: identityDown.status,
    code: identityDown.json?.error?.code,
    has_success_body: identityDown.json?.token !== undefined,
  };
  assert(identityDown.status === 503, `Identity outage must be 503, got ${identityDown.status}`);
  assert(identityDown.json?.token === undefined, 'Identity outage must not return a sync token');
  docker('start', identityContainer);
  await waitReady(17001);
  const afterIdentity = await request(gatewayBase, 'GET', '/v1/sync', token);
  assert(afterIdentity.status === 200, `Identity recovery sync failed ${afterIdentity.status}`);

  docker('stop', collaborationContainer);
  const collaborationDown = await request(gatewayBase, 'GET', '/v1/sync', token);
  collaborationOutage = {
    status: collaborationDown.status,
    code: collaborationDown.json?.error?.code,
    has_success_body: collaborationDown.json?.token !== undefined,
  };
  assert(collaborationDown.status === 503, `Collaboration outage must be 503, got ${collaborationDown.status}`);
  assert(collaborationDown.json?.token === undefined, 'Collaboration outage must not return a sync token');
} finally {
  docker('start', identityContainer);
  docker('start', collaborationContainer);
}
await waitReady(17001);
await waitReady(17002);
const recovered = await request(gatewayBase, 'GET', '/v1/sync', token);
assert(recovered.status === 200, `dependency recovery sync failed ${recovered.status}`);

console.log(
  JSON.stringify(
    {
      identity_outage: identityOutage,
      collaboration_outage: collaborationOutage,
      recovered_status: recovered.status,
      fabricated_empty_or_token: false,
    },
    null,
    2,
  ),
);
