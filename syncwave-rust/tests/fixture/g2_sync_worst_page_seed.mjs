// G2 reusable real worst-page seed for Web/Electron fallback testing.
// Creates a real login-capable account via public APIs only, with 100 group
// rooms whose last messages are 8192-byte control-character text. The control
// characters expand ~6x in JSON, so /v1/sync?limit=100 through the real BFF is
// deterministically over 2 MiB and returns 502 `sync_response_too_large`, while
// smaller limits succeed (bounded fallback). No tokens are printed.
//
// Usage: node syncwave-rust/tests/fixture/g2_sync_worst_page_seed.mjs
// Account password: the shared fixture test password used by all fixtures.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const password = process.env.G2_TEST_PASSWORD ?? 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const ROOM_COUNT = 100;
const MESSAGE = '\u0001'.repeat(8192);
const LIMITS = [100, 40, 20, 10, 5, 1];

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

async function mapLimit(items, limit, operation) {
  const results = new Array(items.length);
  let next = 0;
  let failure = null;
  async function worker() {
    while (true) {
      if (failure) return;
      const index = next;
      next += 1;
      if (index >= items.length) return;
      try {
        results[index] = await operation(items[index]);
      } catch (error) {
        failure = error;
        return;
      }
    }
  }
  await Promise.all(Array.from({ length: limit }, () => worker()));
  if (failure) throw failure;
  return results;
}

async function request(base, method, pathName, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(120_000),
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
  return {
    status: response.status,
    json,
    bytes: Buffer.byteLength(text),
    requestIdHeader: response.headers.get('x-request-id'),
  };
}

async function user(prefix, deviceName) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register ${prefix} failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: deviceName, platform: 'test' },
  });
  assert(loggedIn.status === 200, `login ${prefix} failed ${loggedIn.status}`);
  return {
    id: loggedIn.json.user.id,
    username,
    token: loggedIn.json.access_token,
  };
}

const owner = await user('g2worst', 'G2 worst seed owner');
const friend = await user('g2worstf', 'G2 worst seed friend');
await makeFriends(collaborationBase, owner, friend);

const rooms = await mapLimit(Array.from({ length: ROOM_COUNT }, (_, index) => index), 3, async index => {
  const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
    type: 'group',
    name: `G2 worst ${index} ${crypto.randomBytes(2).toString('hex')}`,
    member_ids: [friend.id],
  });
  assert(created.status === 201, `room ${index} create failed ${created.status}`);
  const sent = await request(
    collaborationBase,
    'POST',
    `/v1/rooms/${created.json.id}/messages`,
    owner.token,
    {
      client_msg_id: `g2worst-${index}-${crypto.randomBytes(6).toString('hex')}`,
      content_type: 'text/plain',
      content: MESSAGE,
    },
  );
  assert(sent.status === 200, `room ${index} message failed ${sent.status}`);
  return created.json.id;
});

const limits = {};
let firstSuccessLimit = null;
for (const limit of LIMITS) {
  const response = await request(gatewayBase, 'GET', `/v1/sync?limit=${limit}`, owner.token);
  limits[String(limit)] = {
    status: response.status,
    bytes: response.bytes,
    error_code: response.json?.error?.code ?? null,
    has_token: typeof response.json?.token === 'string',
    request_id_matches_header:
      response.json?.error?.request_id !== undefined &&
      response.json.error.request_id === response.requestIdHeader,
    rooms_in_page: Array.isArray(response.json?.rooms?.items)
      ? response.json.rooms.items.length
      : null,
    segments_present: ['token', 'control', 'rooms', 'contacts', 'friend_requests', 'blocks'].every(
      key => key in (response.json ?? {}),
    ),
  };
  if (response.status === 200 && firstSuccessLimit === null) firstSuccessLimit = limit;
}

assert(limits['100'].status === 502, `limit=100 should be over 2 MiB, got ${limits['100'].status}`);
assert(limits['100'].error_code === 'sync_response_too_large', 'limit=100 stable error code');
assert(limits['100'].has_token === false, 'over-limit response must not carry a token');
assert(firstSuccessLimit !== null, 'at least one bounded limit should succeed');
assert(limits['1'].status === 200, 'limit=1 should succeed');

console.log(
  JSON.stringify(
    {
      owner_username: owner.username,
      owner_user_id: owner.id,
      friend_username: friend.username,
      friend_user_id: friend.id,
      password_note: 'shared fixture test password (not printed)',
      created_at: new Date().toISOString(),
      room_count: ROOM_COUNT,
      room_ids_sample: rooms.slice(0, 3),
      message_bytes: Buffer.byteLength(MESSAGE),
      message_escape: 'U+0001 x 8192 (6x JSON escaping)',
      bff_sync_by_limit: limits,
      first_success_limit: firstSuccessLimit,
    },
    null,
    2,
  ),
);
