// G2 real 2 MiB sync page measurement and failure fixture.
// Builds a real worst-case v3 page through the public HTTP APIs (100 rooms with
// 8192-byte last messages, 100 contacts with 60-char remarks, 100 pending
// requests with 200-char messages, 100 blocks), measures the real BFF response,
// then proves an over-2MiB real response fails stably without truncation,
// token issuance or cursor advancement. No mock upstream, no fabricated page.
import crypto from 'node:crypto';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const TWO_MIB = 2 * 1024 * 1024;
const ROOM_COUNT = 100;
const CONTACT_PEERS = 99;
const PENDING_PEERS = 100;
const BLOCK_PEERS = 100;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

async function mapLimit(items, limit, operation) {
  assert(Number.isInteger(limit) && limit > 0, 'mapLimit requires a positive limit');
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
        results[index] = await operation(items[index], index);
      } catch (error) {
        failure = error;
        return;
      }
    }
  }
  await Promise.all(
    Array.from({ length: Math.min(limit, Math.max(items.length, 1)) }, () => worker()),
  );
  if (failure) throw failure;
  return results;
}

async function request(base, method, pathName, token, body, timeoutMs = 120_000) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(timeoutMs),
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
    text,
    bytes: Buffer.byteLength(text),
    contentLength: response.headers.get('content-length'),
    requestIdHeader: response.headers.get('x-request-id'),
  };
}

async function registerUser(prefix) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  return { id: registered.json.user.id, username };
}

async function loginUser(account, deviceName) {
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username: account.username,
    password,
    device: { name: deviceName, platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { ...account, token: loggedIn.json.access_token };
}

async function user(prefix, deviceName) {
  return loginUser(await registerUser(prefix), deviceName);
}

async function makeFriends(requester, target) {
  const sent = await request(collaborationBase, 'POST', '/v1/contacts/requests', requester.token, {
    target_id: target.id,
  });
  assert(
    sent.status === 200 || sent.status === 201,
    `friend request failed ${sent.status} ${sent.json?.error?.code ?? ''}`,
  );
  if (sent.json?.outcome === 'accepted' || sent.json?.outcome === 'already_friends') return;
  const pending = sent.json?.request;
  assert(pending?.id, 'friend request did not return a request id');
  const accepted = await request(
    collaborationBase,
    'POST',
    `/v1/contacts/requests/${pending.id}/accept`,
    target.token,
  );
  assert(accepted.status === 200, `friend accept failed ${accepted.status}`);
}

async function patchRemark(owner, peerId, remark) {
  const patched = await request(
    collaborationBase,
    'PATCH',
    `/v1/contacts/${peerId}`,
    owner.token,
    { remark },
  );
  assert(patched.status === 200, `remark failed ${patched.status} ${patched.json?.error?.code ?? ''}`);
}

function sync(account, since, limit) {
  const query = new URLSearchParams({ limit: String(limit) });
  if (since) query.set('since', since);
  return request(gatewayBase, 'GET', `/v1/sync?${query}`, account.token);
}

function assertErrorEnvelope(response, expectedCode) {
  assert(response.status === 502, `over-limit sync must be 502, got ${response.status}`);
  const error = response.json?.error;
  assert(error, 'error envelope missing');
  assert(error.code === expectedCode, `error code ${error.code}`);
  assert(error.message === 'Sync response exceeded the size limit', 'stable error message');
  assert(error.reset_scope === undefined, 'size error must not carry reset_scope');
  assert(/^[0-9a-f]{32}$/.test(error.request_id ?? ''), 'size error request_id');
  assert(response.requestIdHeader === error.request_id, 'x-request-id matches error request_id');
  assert(!('token' in response.json), 'error body must not carry a token');
  assert(!('rooms' in response.json), 'error body must not carry partial rooms');
  assert(!('contacts' in response.json), 'error body must not carry partial contacts');
  assert(!response.text.includes('"token"'), 'raw error body must not contain a token field');
  assert(response.bytes < 4_096, `error envelope must be small, got ${response.bytes} bytes`);
}

// Large real page content. 8192-byte text messages are allowed by Collaboration;
// quotes stress JSON escaping (2x) and U+0001 stresses control-char escaping (6x).
const PLAIN_MESSAGE = 'a'.repeat(8192);
const QUOTE_MESSAGE = '"'.repeat(8192);
const CONTROL_MESSAGE = '\u0001'.repeat(8192);
const REMARK = '"'.repeat(60);
const REQUEST_MESSAGE = '"'.repeat(200);

const owner = await user('szown', 'G2 sync size owner');
const friend = await user('szfrd', 'G2 sync size friend');
await makeFriends(owner, friend);
await patchRemark(owner, friend.id, REMARK);

// 99 more friends with a max-length remark (100 contacts total).
const contactPeers = await mapLimit(
  Array.from({ length: CONTACT_PEERS }, (_, index) => index),
  4,
  async index => {
    const peer = await user(`szc${index}`, 'G2 sync size contact');
    const sent = await request(collaborationBase, 'POST', '/v1/contacts/requests', peer.token, {
      target_id: owner.id,
    });
    assert(sent.status === 201, `contact request ${index} failed ${sent.status}`);
    const accepted = await request(
      collaborationBase,
      'POST',
      `/v1/contacts/requests/${sent.json.request.id}/accept`,
      owner.token,
    );
    assert(accepted.status === 200, `contact accept ${index} failed ${accepted.status}`);
    await patchRemark(owner, peer.id, REMARK);
    return peer;
  },
);

// 100 pending incoming requests with a max-length message (not friends).
const pendingPeers = await mapLimit(
  Array.from({ length: PENDING_PEERS }, (_, index) => index),
  4,
  async index => {
    const peer = await user(`szp${index}`, 'G2 sync size pending');
    const sent = await request(collaborationBase, 'POST', '/v1/contacts/requests', peer.token, {
      target_id: owner.id,
      message: REQUEST_MESSAGE,
    });
    assert(sent.status === 201, `pending request ${index} failed ${sent.status}`);
    return { peer, requestId: sent.json.request.id };
  },
);

// 100 blocks (distinct users, no friendship/pending relationship).
const blockPeers = await mapLimit(
  Array.from({ length: BLOCK_PEERS }, (_, index) => index),
  4,
  async index => {
    const peer = await registerUser(`szb${index}`);
    const blocked = await request(
      collaborationBase,
      'PUT',
      `/v1/contacts/blocks/${peer.id}`,
      owner.token,
    );
    assert(blocked.status === 204, `block ${index} failed ${blocked.status}`);
    return peer;
  },
);

// 100 group rooms (owner + friend) each with one 8192-byte last message.
const rooms = await mapLimit(
  Array.from({ length: ROOM_COUNT }, (_, index) => index),
  3,
  async index => {
    const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
      type: 'group',
      name: `G2 size ${index} ${crypto.randomBytes(3).toString('hex')}`,
      member_ids: [friend.id],
    });
    assert(created.status === 201, `room ${index} create failed ${created.status}`);
    const roomId = created.json.id;
    const sent = await request(
      collaborationBase,
      'POST',
      `/v1/rooms/${roomId}/messages`,
      owner.token,
      {
        client_msg_id: `size-${index}-${crypto.randomBytes(6).toString('hex')}`,
        content_type: 'text/plain',
        content: PLAIN_MESSAGE,
      },
    );
    assert(sent.status === 200, `room ${index} plain message failed ${sent.status}`);
    return roomId;
  },
);

const ordinary = await sync(owner, undefined, 100);
assert(
  ordinary.status === 200,
  `ordinary worst page must be 200 under 2MiB, got ${ordinary.status} ${ordinary.json?.error?.code ?? ''}`,
);
assert(ordinary.bytes <= TWO_MIB, `ordinary page exceeded 2MiB: ${ordinary.bytes}`);
const ordinaryPage = ordinary.json;
for (const [segment, expected] of [
  ['rooms', ROOM_COUNT],
  ['contacts', CONTACT_PEERS + 1],
  ['friend_requests', PENDING_PEERS],
  ['blocks', BLOCK_PEERS],
  ['control', ROOM_COUNT],
]) {
  assert(
    Array.isArray(ordinaryPage[segment]?.items) && ordinaryPage[segment].items.length === expected,
    `${segment} expected ${expected} items, got ${ordinaryPage[segment]?.items?.length}`,
  );
  assert(ordinaryPage[segment].has_more === false, `${segment} full page should be complete`);
}
assert(ordinaryPage.token.startsWith('v3.'), 'ordinary token must be v3');
const ordinaryRoom = ordinaryPage.rooms.items[0];
assert(ordinaryRoom.last_message?.content === PLAIN_MESSAGE, 'ordinary last_message passthrough');
const ordinaryToken = ordinaryPage.token;

// Escape-heavy real page (quotes). If allowed data fits it must be complete and
// under the cap; otherwise the BFF must return the same stable size error.
await mapLimit(
  Array.from({ length: ROOM_COUNT }, (_, index) => index),
  3,
  async index => {
    const sent = await request(
      collaborationBase,
      'POST',
      `/v1/rooms/${rooms[index]}/messages`,
      owner.token,
      {
        client_msg_id: `quote-${index}-${crypto.randomBytes(6).toString('hex')}`,
        content_type: 'text/plain',
        content: QUOTE_MESSAGE,
      },
    );
    assert(sent.status === 200, `room ${index} quote message failed ${sent.status}`);
  },
);
const quotes = await sync(owner, ordinaryToken, 100);
if (quotes.status === 200) {
  assert(quotes.bytes <= TWO_MIB, `quotes page exceeded 2MiB: ${quotes.bytes}`);
} else {
  assertErrorEnvelope(quotes, 'sync_response_too_large');
}

// Control-char real page: JSON escaping makes each 8192-byte message ~49 KiB,
// so the real 100-room page deterministically exceeds 2 MiB.
await mapLimit(
  Array.from({ length: ROOM_COUNT }, (_, index) => index),
  3,
  async index => {
    const sent = await request(
      collaborationBase,
      'POST',
      `/v1/rooms/${rooms[index]}/messages`,
      owner.token,
      {
        client_msg_id: `control-${index}-${crypto.randomBytes(6).toString('hex')}`,
        content_type: 'text/plain',
        content: CONTROL_MESSAGE,
      },
    );
    assert(sent.status === 200, `room ${index} control message failed ${sent.status}`);
  },
);
const oversized = await sync(owner, ordinaryToken, 100);
assertErrorEnvelope(oversized, 'sync_response_too_large');

// The failed request must not consume or advance the cursor: the same prior
// token still works for a smaller page that fits under 2 MiB, and the full page
// still fails deterministically.
const smaller = await sync(owner, ordinaryToken, 5);
assert(smaller.status === 200, `limit=5 must still succeed, got ${smaller.status}`);
assert(smaller.bytes <= TWO_MIB, `limit=5 exceeded 2MiB: ${smaller.bytes}`);
assert(smaller.json.token.startsWith('v3.'), 'smaller page token v3');
assert(smaller.json.rooms.items.length === 5, 'smaller page room count');
for (const room of smaller.json.rooms.items) {
  assert(
    room.last_message?.content === CONTROL_MESSAGE,
    'smaller page must carry the full 8192-byte last message without truncation',
  );
}
const oversizedAgain = await sync(owner, ordinaryToken, 100);
assertErrorEnvelope(oversizedAgain, 'sync_response_too_large');

console.log(
  JSON.stringify(
    {
      setup: {
        rooms: ROOM_COUNT,
        contacts: CONTACT_PEERS + 1,
        pending_requests: pendingPeers.length,
        blocks: blockPeers.length,
      },
      ordinary_full_page: {
        status: ordinary.status,
        bytes: ordinary.bytes,
        content_length_header: ordinary.contentLength,
        under_2mib: ordinary.bytes <= TWO_MIB,
        segments: {
          control: ordinaryPage.control.items.length,
          rooms: ordinaryPage.rooms.items.length,
          contacts: ordinaryPage.contacts.items.length,
          friend_requests: ordinaryPage.friend_requests.items.length,
          blocks: ordinaryPage.blocks.items.length,
        },
      },
      escape_heavy_page: {
        status: quotes.status,
        bytes: quotes.bytes,
        under_2mib: quotes.status === 200 && quotes.bytes <= TWO_MIB,
        error_code: quotes.json?.error?.code ?? null,
      },
      oversized_page: {
        status: oversized.status,
        bytes: oversized.bytes,
        error_code: oversized.json?.error?.code ?? null,
        has_token: 'token' in (oversized.json ?? {}),
        retry_same_cursor_limit5_status: smaller.status,
        retry_same_cursor_limit5_bytes: smaller.bytes,
        smaller_page_message_bytes: Buffer.byteLength(smaller.json.rooms.items[0].last_message.content),
        full_page_retry_status: oversizedAgain.status,
        full_page_retry_error_code: oversizedAgain.json?.error?.code ?? null,
      },
      contact_peer_ids: contactPeers.length,
    },
    null,
    2,
  ),
);
