// S5 recall + original-key ACK + removed/rejoined sender permission checks.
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
    device: { name: 'S5 ACK recall', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function send(account, roomId, clientMsgId, content) {
  return request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, account.token, {
    client_msg_id: clientMsgId,
    content_type: 'text/plain',
    content,
  });
}

const owner = await user('aro');
const sender = await user('ars');
await makeFriends(collaborationBase, owner, sender);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S5 ack recall ${Date.now()}`,
  member_ids: [sender.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;

const members = await request(collaborationBase, 'GET', `/v1/rooms/${roomId}/members`, owner.token);
assert(members.status === 200, `list members failed ${members.status}`);
const senderMember = members.json.items.find(member => member.user_id === sender.id);
assert(senderMember, 'sender membership missing');

const key = `ack-${crypto.randomBytes(6).toString('hex')}`;
const original = await send(sender, roomId, key, 'original payload');
assert(original.status === 200, `original send failed ${original.status}`);

// Explicit legal positive 63-bit test ID that no service worker has generated.
const MISSING_MESSAGE_ID = '9223372036854775807';

const recalled = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${original.json.message_id}/recall`,
  sender.token,
);
assert(recalled.status === 200 && recalled.json.version === 2, 'recall failed');

const replay = await send(sender, roomId, key, 'original payload');
assert(replay.status === 200, `same-key replay failed ${replay.status}`);
assert(replay.json.message_id === original.json.message_id, 'same key must keep message identity');
assert(replay.json.room_seq === original.json.room_seq, 'same key must keep original room_seq');
assert(!('content' in replay.json), 'minimal ACK must not contain content');

const conflict = await send(sender, roomId, key, 'different payload');
assert(conflict.status === 409 && conflict.json?.error?.code === 'message_conflict', 'diff content must conflict');

const newKey = await send(sender, roomId, `new-${crypto.randomBytes(4).toString('hex')}`, 'post-recall new key');
assert(newKey.status === 200, `new key after recall failed ${newKey.status}`);

const removed = await request(
  collaborationBase,
  'DELETE',
  `/v1/rooms/${roomId}/members/${sender.id}?expected_epoch=${senderMember.membership_epoch}`,
  owner.token,
);
assert(removed.status === 204, `remove sender failed ${removed.status}`);
const removedReplay = await send(sender, roomId, key, 'original payload');
assert(removedReplay.status === 200, `removed sender original-key ACK failed ${removedReplay.status}`);
assert(removedReplay.json.message_id === original.json.message_id, 'removed ACK identity changed');
const removedNewKey = await send(sender, roomId, `removed-${crypto.randomBytes(4).toString('hex')}`, 'must fail');
assert(
  removedNewKey.status === 403 && removedNewKey.json?.error?.code === 'not_room_member',
  `removed sender new key must be denied, got ${removedNewKey.status}`,
);
const removedRecall = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${original.json.message_id}/recall`,
  sender.token,
);
assert(removedRecall.status === 403 && removedRecall.json?.error?.code === 'not_room_member', 'removed recall must be denied');

const readded = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: sender.id },
);
assert(readded.status === 201 && readded.json.membership_epoch > senderMember.membership_epoch, 'readd must advance epoch');
const rejoinReplay = await send(sender, roomId, key, 'original payload');
assert(rejoinReplay.status === 200 && rejoinReplay.json.message_id === original.json.message_id, 'rejoined original-key ACK changed');
const rejoinInvisibleRecall = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${original.json.message_id}/recall`,
  sender.token,
);
assert(
  rejoinInvisibleRecall.status === 403 &&
    rejoinInvisibleRecall.json?.error?.code === 'message_not_visible',
  `pre-join recall after rejoin must be message_not_visible, got ${rejoinInvisibleRecall.status}`,
);
const missingRecall = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${MISSING_MESSAGE_ID}/recall`,
  sender.token,
);
assert(
  missingRecall.status === 404 && missingRecall.json?.error?.code === 'message_not_found',
  `missing message recall must be message_not_found, got ${missingRecall.status}`,
);
const rejoinNewKey = await send(sender, roomId, `rejoin-${crypto.randomBytes(4).toString('hex')}`, 'after rejoin');
assert(rejoinNewKey.status === 200, `rejoined new key failed ${rejoinNewKey.status}`);

const concurrentMessage = await send(
  sender,
  roomId,
  `concurrent-${crypto.randomBytes(4).toString('hex')}`,
  'concurrent recall',
);
assert(concurrentMessage.status === 200, `concurrent setup send failed ${concurrentMessage.status}`);
const concurrentRecall = await Promise.all([
  request(
    collaborationBase,
    'POST',
    `/v1/rooms/${roomId}/messages/${concurrentMessage.json.message_id}/recall`,
    sender.token,
  ),
  request(
    collaborationBase,
    'POST',
    `/v1/rooms/${roomId}/messages/${concurrentMessage.json.message_id}/recall`,
    sender.token,
  ),
]);
assert(
  concurrentRecall.every(response => response.status === 200),
  'concurrent recall requests must both return the tombstone',
);
assert(
  concurrentRecall.every(response => response.json.version === 2),
  'concurrent recall must not double-increment the message version',
);

console.log(
  JSON.stringify(
    {
      original_message_id: original.json.message_id,
      same_key_replay_ack: true,
      different_content_conflict: true,
      removed_old_key_ack: true,
      removed_new_key_denied: true,
      removed_recall_denied: true,
      rejoin_old_key_ack: true,
      rejoin_invisible_recall_denied: true,
      missing_message_recall_404: true,
      rejoin_new_key_sent: true,
      concurrent_recall_idempotent: true,
    },
    null,
    2,
  ),
);
