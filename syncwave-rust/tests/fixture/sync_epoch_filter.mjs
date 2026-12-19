// S5 filtered-empty page advancement and membership-epoch reset via real HTTP.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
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

async function user(prefix) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S5 epoch filter', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function send(owner, roomId, content) {
  const sent = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
    client_msg_id: `ef-${crypto.randomBytes(5).toString('hex')}`,
    content_type: 'text/plain',
    content,
  });
  assert(sent.status === 200, `send failed ${sent.status} ${sent.text}`);
  return sent.json;
}

const owner = await user('efo');
const member = await user('efm');
const latecomer = await user('efl');
await makeFriends(collaborationBase, owner, member);
await makeFriends(collaborationBase, owner, latecomer);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S5 epoch filter ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;

const firstMessage = await send(owner, roomId, 'pre-join private message');
const added = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: latecomer.id },
);
assert(added.status === 201, `add latecomer failed ${added.status}`);
const epoch1 = added.json.membership_epoch;

const history = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=50`,
  latecomer.token,
);
assert(history.status === 200, `latecomer history failed ${history.status}`);
assert(history.json.items.length === 0, 'latecomer must not see pre-join history');
const baseline = history.json.change_token;

const recalled = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${firstMessage.message_id}/recall`,
  owner.token,
);
assert(recalled.status === 200, `recall failed ${recalled.status}`);

const filtered = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(baseline)}&limit=1`,
  latecomer.token,
);
assert(filtered.status === 200, `filtered after_change failed ${filtered.status} ${filtered.text}`);
assert(filtered.json.items.length === 0, 'pre-join recall update must be filtered');
assert(filtered.json.has_more === false, 'filtered page must still complete its scan');

const secondMessage = await send(owner, roomId, 'post-join visible message');
const advanced = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(filtered.json.next)}&limit=1`,
  latecomer.token,
);
assert(advanced.status === 200, `advanced after_change failed ${advanced.status} ${advanced.text}`);
assert(
  advanced.json.items.some(item => item.id === secondMessage.message_id),
  'filtered page must have advanced the scan position to the next change',
);

const removed = await request(
  collaborationBase,
  'DELETE',
  `/v1/rooms/${roomId}/members/${latecomer.id}?expected_epoch=${epoch1}`,
  owner.token,
);
assert(removed.status === 204, `remove latecomer failed ${removed.status} ${removed.text}`);
const readded = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: latecomer.id },
);
assert(readded.status === 201 && readded.json.membership_epoch > epoch1, 'readd epoch did not advance');

const epochReset = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(baseline)}&limit=1`,
  latecomer.token,
);
assert(
  epochReset.status === 409 &&
    epochReset.json?.error?.code === 'reset_required' &&
    epochReset.json?.error?.reset_scope === 'room',
  `epoch change must reset room scope, got ${epochReset.status} ${epochReset.text}`,
);

console.log(
  JSON.stringify(
    {
      filtered_empty_page_advanced: true,
      post_join_message_recovered: true,
      epoch1,
      epoch2: readded.json.membership_epoch,
      epoch_reset_scope: epochReset.json.error.reset_scope,
      epoch_reset_http_status: epochReset.status,
    },
    null,
    2,
  ),
);
