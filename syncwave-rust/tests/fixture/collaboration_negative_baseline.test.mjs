// Deliberately failing security/correctness baseline for S3. Each assertion
// expects a vulnerable behavior; the real service must make every test fail.
import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';

const identityBase = 'http://127.0.0.1:17001';
const collaborationBase = 'http://127.0.0.1:17002';
const password = 'correct horse battery';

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
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

async function createUser(prefix) {
  const username = `${prefix}${crypto.randomBytes(9).toString('hex')}`;
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert.equal(registered.status, 201, 'baseline setup register');
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S3 baseline', platform: 'test' },
  });
  assert.equal(loggedIn.status, 200, 'baseline setup login');
  return {
    id: loggedIn.json.user.id,
    token: loggedIn.json.access_token,
  };
}

async function befriend(requester, target) {
  const sent = await request(collaborationBase, 'POST', '/v1/contacts/requests', requester.token, {
    target_id: target.id,
  });
  assert.ok([200, 201].includes(sent.status), 'baseline setup friend request');
  const outcome = sent.json?.outcome;
  if (outcome === 'accepted' || outcome === 'already_friends') return;
  const pending = sent.json?.request;
  if (pending?.status === 'accepted') return;
  assert.ok(pending?.id, 'baseline setup friend request id');
  const accepted = await request(
    collaborationBase,
    'POST',
    `/v1/contacts/requests/${pending.id}/accept`,
    target.token,
  );
  assert.equal(accepted.status, 200, 'baseline setup friend accept');
}

const owner = await createUser('cbo');
const member = await createUser('cbm');
await befriend(owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: 'S3 defect baseline',
  member_ids: [member.id],
});
assert.equal(created.status, 201, 'baseline setup group');
const roomId = created.json.id;

test('defect baseline: stale membership epoch is accepted for mute', async () => {
  const removed = await request(
    collaborationBase,
    'DELETE',
    `/v1/rooms/${roomId}/members/${member.id}?expected_epoch=1`,
    owner.token,
  );
  assert.equal(removed.status, 204);
  const readded = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/members`, owner.token, {
    user_id: member.id,
  });
  assert.equal(readded.status, 201);
  assert.equal(readded.json.membership_epoch, 2);
  const staleMute = await request(
    collaborationBase,
    'PATCH',
    `/v1/rooms/${roomId}/members/${member.id}`,
    owner.token,
    {
      muted_until: new Date(Date.now() + 60_000).toISOString(),
      expected_epoch: 1,
    },
  );
  assert.equal(
    staleMute.status,
    200,
    'VULNERABLE: stale membership epoch was accepted for mute',
  );
});

test('defect baseline: same client_msg_id with different content creates another message', async () => {
  const first = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
    client_msg_id: 'baseline-conflict',
    content_type: 'text/plain',
    content: 'first',
  });
  assert.equal(first.status, 200);
  const second = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
    client_msg_id: 'baseline-conflict',
    content_type: 'text/plain',
    content: 'different',
  });
  assert.equal(
    second.status,
    200,
    'VULNERABLE: same client_msg_id with different content created a second message',
  );
});

test('defect baseline: a muted member can send a new message key', async () => {
  const muted = await request(
    collaborationBase,
    'PATCH',
    `/v1/rooms/${roomId}/members/${member.id}`,
    owner.token,
    {
      muted_until: new Date(Date.now() + 60_000).toISOString(),
      expected_epoch: 2,
    },
  );
  assert.equal(muted.status, 200);
  const sent = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, member.token, {
    client_msg_id: 'baseline-muted-send',
    content_type: 'text/plain',
    content: 'should be blocked',
  });
  assert.equal(
    sent.status,
    200,
    'VULNERABLE: a muted member sent a new message key',
  );
});

test('defect baseline: read position can move backwards', async () => {
  const advanced = await request(
    collaborationBase,
    'PUT',
    `/v1/rooms/${roomId}/read`,
    member.token,
    { last_read_seq: 1 },
  );
  assert.equal(advanced.status, 200);
  const regressed = await request(
    collaborationBase,
    'PUT',
    `/v1/rooms/${roomId}/read`,
    member.token,
    { last_read_seq: 0 },
  );
  assert.equal(
    regressed.status,
    200,
    'VULNERABLE: read position moved backwards',
  );
});

test('defect baseline: non-friends can create a direct room', async () => {
  const left = await createUser('cbd1');
  const right = await createUser('cbd2');
  const direct = await request(collaborationBase, 'POST', '/v1/rooms', left.token, {
    type: 'direct',
    member_ids: [right.id],
  });
  assert.equal(
    direct.status,
    201,
    'VULNERABLE: non-friends created a direct room',
  );
});

test('defect baseline: a non-friend can be invited to a group', async () => {
  const outsider = await createUser('cbx');
  const invited = await request(
    collaborationBase,
    'POST',
    `/v1/rooms/${roomId}/members`,
    owner.token,
    { user_id: outsider.id },
  );
  assert.equal(
    invited.status,
    201,
    'VULNERABLE: a non-friend was invited to a group',
  );
});

test('defect baseline: a removed friendship still allows a new direct message key', async () => {
  const left = await createUser('cbz1');
  const right = await createUser('cbz2');
  await befriend(left, right);
  const direct = await request(collaborationBase, 'POST', '/v1/rooms', left.token, {
    type: 'direct',
    member_ids: [right.id],
  });
  assert.equal(direct.status, 201, 'baseline setup direct room');
  const removed = await request(
    collaborationBase,
    'DELETE',
    `/v1/contacts/${right.id}`,
    left.token,
  );
  assert.equal(removed.status, 204, 'baseline setup unfriend');
  const sent = await request(
    collaborationBase,
    'POST',
    `/v1/rooms/${direct.json.id}/messages`,
    left.token,
    {
      client_msg_id: 'baseline-unfriended-key',
      content_type: 'text/plain',
      content: 'should be blocked',
    },
  );
  assert.equal(
    sent.status,
    200,
    'VULNERABLE: an unfriended pair wrote a new direct message key',
  );
});

test('defect baseline: a blocked user can still send a friend request', async () => {
  const blocker = await createUser('cbb1');
  const blocked = await createUser('cbb2');
  const blockedResponse = await request(
    collaborationBase,
    'PUT',
    `/v1/contacts/blocks/${blocked.id}`,
    blocker.token,
  );
  assert.equal(blockedResponse.status, 204, 'baseline setup block');
  const sent = await request(
    collaborationBase,
    'POST',
    '/v1/contacts/requests',
    blocked.token,
    { target_id: blocker.id },
  );
  assert.equal(
    sent.status,
    200,
    'VULNERABLE: a blocked user sent a friend request',
  );
});
