// S2 real-entry budget probe. Run with the local Identity env file:
//   node --env-file=identity.local.env tests/fixture/auth_budget.mjs
// It talks only to the real HTTP service and real PostgreSQL/Redis behind it.
const base = process.env.SYNCWAVE_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationToken = process.env.SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN;
const realtimeToken = process.env.SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN;
if (!collaborationToken || !realtimeToken) throw new Error('missing real internal service tokens');

const stats = new Map();
const passwordOperations = { register: 0, login: 0 };
const tierResults = [];
const base36 = Date.now().toString(36).slice(-8);
const seed = `budg_${base36}`;
const password = 'budget password 123';
let passwordOps = 0;

function record(name, status, elapsed, expected) {
  const entry = stats.get(name) ?? { attempts: 0, acceptable: 0, rejected: 0, statuses: {}, latencies: [] };
  entry.attempts++;
  entry.statuses[status] = (entry.statuses[status] ?? 0) + 1;
  if (expected.includes(status)) entry.acceptable++;
  else entry.rejected++;
  entry.latencies.push(elapsed);
  stats.set(name, entry);
}

async function request(method, path, { token, body } = {}) {
  const started = performance.now();
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  let status = 0, json = null;
  try {
    const response = await fetch(`${base}${path}`, {
      method, headers, body: body === undefined ? undefined : JSON.stringify(body),
    });
    status = response.status;
    const text = await response.text();
    json = text ? JSON.parse(text) : null;
  } catch {
    status = 0;
  }
  return { status, json, ms: performance.now() - started };
}

async function call(name, method, path, options, expected) {
  const result = await request(method, path, options);
  record(name, result.status, result.ms, expected);
  return result;
}

async function concurrent(total, workers, operation) {
  const results = new Array(total);
  let next = 0;
  async function worker() {
    while (true) {
      const index = next++;
      if (index >= total) return;
      results[index] = await operation(index);
    }
  }
  await Promise.all(Array.from({ length: workers }, worker));
  return results;
}

function percentile(values, p) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return Number(sorted[Math.min(sorted.length - 1, Math.ceil(p / 100 * sorted.length) - 1)].toFixed(3));
}
function summarize(entry) {
  return {
    attempts: entry.attempts,
    acceptable: entry.acceptable,
    rejected: entry.rejected,
    statuses: entry.statuses,
    p50_ms: percentile(entry.latencies, 50),
    p95_ms: percentile(entry.latencies, 95),
    p99_ms: percentile(entry.latencies, 99),
  };
}

// Register a real user population (20), then exercise password operations.
const first = await call('register', 'POST', '/v1/auth/register', { body: { username: `${seed}_0`, password } }, [201]);
passwordOps++; passwordOperations.register++;
if (first.status !== 201) throw new Error('budget registration failed');
const userId = first.json.user.id;
for (let index = 1; index < 20; index++) {
  const result = await call('register', 'POST', '/v1/auth/register', { body: { username: `${seed}_${index}`, password } }, [201]);
  passwordOps++; passwordOperations.register++;
  if (result.status !== 201) throw new Error('budget registration failed');
}

// 20 successful logins provide distinct real sessions for logout coverage.
const baseSessions = [];
for (let index = 0; index < 20; index++) {
  const result = await call('login', 'POST', '/v1/auth/login', { body: { username: `${seed}_0`, password } }, [200]);
  passwordOps++; passwordOperations.login++;
  if (result.status !== 200) throw new Error('budget login failed');
  baseSessions.push(result.json);
}
// 80 real wrong-password attempts: every one is a password operation and must be rejected.
for (let index = 0; index < 80; index++) {
  await call('login.invalid', 'POST', '/v1/auth/login', {
    body: { username: `${seed}_0`, password: 'wrong password 123' },
  }, [401]);
  passwordOps++; passwordOperations.login++;
}

let session = { access_token: baseSessions[0].access_token, refresh_token: baseSessions[0].refresh_token };

for (let index = 0; index < 20; index++) {
  await call('users.me.get', 'GET', '/v1/users/me', { token: session.access_token }, [200]);
}
for (let index = 0; index < 20; index++) {
  await call('users.me.patch', 'PATCH', '/v1/users/me', {
    token: session.access_token,
    body: { display_name: `Budget ${index}` },
  }, [200]);
}
for (let index = 0; index < 20; index++) {
  await call('users.get', 'GET', `/v1/users/${userId}`, { token: session.access_token }, [200]);
}
for (let index = 0; index < 20; index++) {
  const issued = await call('ws_ticket.issue', 'POST', '/v1/auth/ws-ticket', { token: session.access_token }, [200]);
  if (issued.status !== 200) throw new Error('budget ws-ticket failed');
  await call('internal.ws_ticket.verify', 'POST', '/internal/v1/auth/ws-tickets/verify', {
    token: realtimeToken, body: { ticket: issued.json.ticket },
  }, [200]);
}
for (let index = 0; index < 20; index++) {
  await call('internal.sessions.verify', 'POST', '/internal/v1/auth/sessions/verify', {
    token: collaborationToken, body: { access_token: session.access_token },
  }, [200]);
}
for (let index = 0; index < 20; index++) {
  await call('internal.users.batch', 'POST', '/internal/v1/users/batch', {
    token: collaborationToken, body: { user_ids: [userId] },
  }, [200]);
}
for (let index = 0; index < 20; index++) {
  const rotated = await call('refresh', 'POST', '/v1/auth/refresh', { body: { refresh_token: session.refresh_token } }, [200]);
  if (rotated.status !== 200) throw new Error('budget refresh failed');
  session = { access_token: rotated.json.access_token, refresh_token: rotated.json.refresh_token };
}
for (let index = 0; index < baseSessions.length; index++) {
  const tokens = index === 0 ? session : baseSessions[index];
  await call('logout', 'POST', '/v1/auth/logout', { token: tokens.access_token }, [204]);
}

// S2 concurrency matrix: 1/5/10 workers, 100 refresh attempts per tier.
const refreshTiers = [1, 5, 10];
for (const workers of refreshTiers) {
  const setup = await call('login.setup', 'POST', '/v1/auth/login', {
    body: { username: `${seed}_0`, password },
  }, [200]);
  passwordOps++; passwordOperations.login++;
  if (setup.status !== 200) throw new Error('budget refresh tier setup failed');
  const refreshToken = setup.json.refresh_token;
  const results = await concurrent(100, workers, async () => {
    const result = await request('POST', '/v1/auth/refresh', { body: { refresh_token: refreshToken } });
    record(`refresh.tier.${workers}`, result.status, result.ms, [200, 401]);
    return result.status;
  });
  const successes = results.filter(status => status === 200).length;
  const failures = results.filter(status => status === 401).length;
  const unexpected = results.filter(status => status !== 200 && status !== 401).length;
  tierResults.push({ operation: 'refresh', workers, attempts: 100, successes, unauthorized: failures, unexpected, exactly_one_success: successes === 1 });
  if (successes !== 1 || unexpected !== 0) throw new Error(`refresh tier ${workers} did not serialize to one success`);
}

// S2 concurrency matrix: one real one-time ticket consumed by 1/5/10 workers,
// 100 attempts per tier.
for (const workers of refreshTiers) {
  const setup = await call('login.setup', 'POST', '/v1/auth/login', {
    body: { username: `${seed}_0`, password },
  }, [200]);
  passwordOps++; passwordOperations.login++;
  if (setup.status !== 200) throw new Error('budget ticket tier setup failed');
  const issued = await call('ws_ticket.issue', 'POST', '/v1/auth/ws-ticket', { token: setup.json.access_token }, [200]);
  if (issued.status !== 200) throw new Error('budget ticket tier issuance failed');
  const ticket = issued.json.ticket;
  const results = await concurrent(100, workers, async () => {
    const result = await request('POST', '/internal/v1/auth/ws-tickets/verify', {
      token: realtimeToken, body: { ticket },
    });
    record(`ws_ticket.verify.tier.${workers}`, result.status, result.ms, [200, 401]);
    return result.status;
  });
  const successes = results.filter(status => status === 200).length;
  const failures = results.filter(status => status === 401).length;
  const unexpected = results.filter(status => status !== 200 && status !== 401).length;
  tierResults.push({ operation: 'ws_ticket.verify', workers, attempts: 100, successes, unauthorized: failures, unexpected, exactly_one_success: successes === 1 });
  if (successes !== 1 || unexpected !== 0) throw new Error(`ticket tier ${workers} was not consumed exactly once`);
}

const report = {
  timestamp: new Date().toISOString(),
  base,
  passwordOps,
  passwordOperations,
  endpoints: Object.fromEntries([...stats.entries()].map(([name, entry]) => [name, summarize(entry)])),
  concurrencyTiers: tierResults,
};
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
const minimum20 = [
  'register', 'login', 'login.invalid', 'users.me.get', 'users.me.patch', 'users.get',
  'ws_ticket.issue', 'internal.ws_ticket.verify', 'internal.sessions.verify',
  'internal.users.batch', 'refresh', 'logout',
];
const shortfalls = minimum20.filter(name => (stats.get(name)?.attempts ?? 0) < 20);
const rejected = [...stats.entries()].filter(([, entry]) => entry.rejected > 0).map(([name]) => name);
if (passwordOps < 100 || shortfalls.length || rejected.length) {
  console.error(JSON.stringify({ shortfalls, rejected, passwordOps }));
  process.exitCode = 1;
}
