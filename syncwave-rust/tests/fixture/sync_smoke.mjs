// S5 protocol smoke against real Identity, Collaboration, Realtime BFF,
// Outbox/Router/Gateway processes. No in-memory business substitutes.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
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

async function loginUser(prefix, deviceName) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: deviceName, platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token, username, password };
}

async function loginAgain(account, deviceName) {
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username: account.username,
    password: account.password,
    device: { name: deviceName, platform: 'test' },
  });
  assert(loggedIn.status === 200, `relogin failed ${loggedIn.status}`);
  return { id: account.id, token: loggedIn.json.access_token, username: account.username };
}

const owner = await loginUser('synco', 'S5 sync owner');
const ownerSecondDevice = await loginAgain(owner, 'S5 sync owner second device');
const member = await loginUser('syncm', 'S5 sync member');
const outsider = await loginUser('syncx', 'S5 sync outsider');
await makeFriends(collaborationBase, owner, member);

const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S5 sync ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;

const noAuth = await request(gatewayBase, 'GET', '/v1/sync');
assert(noAuth.status === 401, `sync must require auth, got ${noAuth.status}`);
const unknownQuery = await request(gatewayBase, 'GET', '/v1/sync?unknown=1', owner.token);
assert(unknownQuery.status === 400, `sync must reject unknown query, got ${unknownQuery.status}`);
const badLimit = await request(gatewayBase, 'GET', '/v1/sync?limit=0', owner.token);
assert(badLimit.status === 400, `sync must reject limit=0, got ${badLimit.status}`);

const first = await request(gatewayBase, 'GET', '/v1/sync', owner.token);
assert(first.status === 200, `sync failed ${first.status} ${first.text}`);
assert(typeof first.json.token === 'string' && first.json.token.length > 20, 'sync token missing');
assert(
  first.json.rooms.items.some(room => room.id === roomId),
  'initial directory must include the visible room',
);

const crossDevice = await request(
  gatewayBase,
  'GET',
  `/v1/sync?since=${encodeURIComponent(first.json.token)}`,
  ownerSecondDevice.token,
);
assert(
  crossDevice.status === 400 && crossDevice.json?.error?.code === 'invalid_cursor',
  `cross-device cursor must be invalid_cursor, got ${crossDevice.status} ${crossDevice.text}`,
);

const crossUser = await request(
  gatewayBase,
  'GET',
  `/v1/sync?since=${encodeURIComponent(first.json.token)}`,
  member.token,
);
assert(
  crossUser.status === 400 && crossUser.json?.error?.code === 'invalid_cursor',
  `cross-user cursor must be invalid_cursor, got ${crossUser.status} ${crossUser.text}`,
);

const sent = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
  client_msg_id: `sync-${crypto.randomBytes(6).toString('hex')}`,
  content_type: 'text/plain',
  content: 'S5 recall candidate',
});
assert(sent.status === 200, `send failed ${sent.status} ${sent.text}`);
const message = sent.json;

const historyBefore = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=50`,
  owner.token,
);
assert(historyBefore.status === 200, `history failed ${historyBefore.status}`);
assert(typeof historyBefore.json.change_token === 'string', 'history must expose change_token');
assert(historyBefore.json.items.some(item => item.id === message.message_id), 'history missing message');
const baseline = historyBefore.json.change_token;

const historyAfter = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_seq=${message.room_seq}&limit=50`,
  owner.token,
);
assert(historyAfter.status === 200, `history after_seq failed ${historyAfter.status}`);
assert(historyAfter.json.items.length === 0, 'after_seq should have no newer message');

const emptyAfterChange = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=`,
  owner.token,
);
assert(emptyAfterChange.status === 200, `empty after_change failed ${emptyAfterChange.status}`);
assert(emptyAfterChange.json.items.length === 0, 'empty after_change must return a baseline only');
assert(typeof emptyAfterChange.json.next === 'string', 'empty after_change must return next');

const recall = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${message.message_id}/recall`,
  owner.token,
);
assert(recall.status === 200, `recall failed ${recall.status} ${recall.text}`);
assert(recall.json.version === 2, `recall version must be 2, got ${recall.json.version}`);
assert(recall.json.content === '', 'recall content must be cleared');
assert(recall.json.recalled_by === owner.id, 'recall actor must be the original sender');

const recallAgain = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${message.message_id}/recall`,
  owner.token,
);
assert(recallAgain.status === 200, `idempotent recall failed ${recallAgain.status}`);
assert(recallAgain.json.version === 2, 'idempotent recall must not bump version');

const memberRecall = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${message.message_id}/recall`,
  member.token,
);
assert(
  memberRecall.status === 403 && memberRecall.json?.error?.code === 'message_recall_forbidden',
  `non-sender recall must be forbidden, got ${memberRecall.status}`,
);
const outsiderRecall = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${message.message_id}/recall`,
  outsider.token,
);
assert(
  outsiderRecall.status === 403 && outsiderRecall.json?.error?.code === 'not_room_member',
  `non-member recall must be not_room_member, got ${outsiderRecall.status}`,
);

const recovered = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(baseline)}`,
  owner.token,
);
assert(recovered.status === 200, `after_change failed ${recovered.status} ${recovered.text}`);
const tombstone = recovered.json.items.find(item => item.id === message.message_id);
assert(tombstone, 'after_change must return the recalled message');
assert(tombstone.version === 2 && tombstone.content === '', 'after_change must carry tombstone');
assert(typeof recovered.json.next === 'string', 'after_change must return next');

const foreignChange = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(baseline)}`,
  ownerSecondDevice.token,
);
assert(
  foreignChange.status === 400 && foreignChange.json?.error?.code === 'invalid_cursor',
  `cross-device change token must be rejected, got ${foreignChange.status} ${foreignChange.text}`,
);

const invalidAfterChange = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=not-a-token`,
  owner.token,
);
assert(
  invalidAfterChange.status === 400 &&
    invalidAfterChange.json?.error?.code === 'invalid_cursor',
  `bad after_change token must be invalid_cursor, got ${invalidAfterChange.status}`,
);

const finalSync = await request(
  gatewayBase,
  'GET',
  `/v1/sync?since=${encodeURIComponent(first.json.token)}`,
  owner.token,
);
assert(finalSync.status === 200, `sync continuation failed ${finalSync.status}`);
assert(typeof finalSync.json.token === 'string', 'sync continuation must return token');

const historyAfterRecall = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=50`,
  owner.token,
);
assert(historyAfterRecall.status === 200, 'history after recall failed');
const historyTombstone = historyAfterRecall.json.items.find(item => item.id === message.message_id);
assert(historyTombstone?.version === 2 && historyTombstone?.content === '', 'history must show tombstone');

const revoked = await loginUser('syncr', 'S5 sync revoke');
const beforeRevoke = await request(gatewayBase, 'GET', '/v1/sync', revoked.token);
assert(beforeRevoke.status === 200, 'revocation setup sync failed');
const logout = await request(identityBase, 'POST', '/v1/auth/logout', revoked.token);
assert(logout.status === 204, `logout failed ${logout.status}`);
const afterRevoke = await request(gatewayBase, 'GET', '/v1/sync', revoked.token);
assert(afterRevoke.status === 401, `revoked session sync must be 401, got ${afterRevoke.status}`);

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      message_id: message.message_id,
      history_change_token: true,
      recall_version: recall.json.version,
      recall_idempotent: true,
      after_change_tombstone: true,
      sync_initial_directory: true,
      cross_device_cursor_rejected: true,
      cross_user_cursor_rejected: true,
      sync_continuation: true,
      history_tombstone: true,
      revoked_session_sync_401: true,
    },
    null,
    2,
  ),
);
