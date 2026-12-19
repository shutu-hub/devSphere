// S5 real floor/reset checks. Prefix rows are removed through the project's
// real PostgreSQL fixture role to simulate retention trimming; tokens still
// carry the old scan positions.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function envPassword(key) {
  const env = fs.readFileSync(path.join(repoRoot, 'syncwave-rust', '.env'), 'utf8');
  const line = env.split(/\r?\n/).find(candidate => candidate.startsWith(`${key}=`));
  assert(line, `missing local env key ${key}`);
  return line.slice(key.length + 1);
}

function sql(statement) {
  const adminPassword = envPassword('PG_ADMIN_PASSWORD');
  return execFileSync(
    'wsl',
    [
      '-d',
      'Ubuntu-22.04',
      '--exec',
      'docker',
      'exec',
      '-e',
      `PGPASSWORD=${adminPassword}`,
      'syncwave-s1-20261215-postgres-1',
      'psql',
      '-X',
      '-At',
      '-U',
      'syncwave_fixture_admin',
      '-d',
      'syncwave_collaboration',
      '-c',
      statement,
    ],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  ).trim();
}

async function request(base, method, pathName, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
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
    device: { name: 'S5 reset trim', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function createRoom(owner, member) {
  const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
    type: 'group',
    name: `S5 trim ${crypto.randomBytes(4).toString('hex')}`,
    member_ids: [member.id],
  });
  assert(created.status === 201, `create room failed ${created.status}`);
  return created.json.id;
}

const owner = await user('trmo');
const member = await user('trmm');
await makeFriends(collaborationBase, owner, member);

// Control log prefix trim while a fixed-H sync round is active.
for (let index = 0; index < 4; index += 1) {
  await createRoom(owner, member);
}
const syncFirst = await request(gatewayBase, 'GET', '/v1/sync?limit=1', owner.token);
assert(syncFirst.status === 200, `initial sync failed ${syncFirst.status} ${syncFirst.text}`);
assert(syncFirst.json.control.has_more, 'control page should have more for trim setup');
sql(
  `DELETE FROM user_control_events WHERE user_id = '${owner.id}' AND control_seq <= 2`,
);
const syncReset = await request(
  gatewayBase,
  'GET',
  `/v1/sync?limit=1&since=${encodeURIComponent(syncFirst.json.token)}`,
  owner.token,
);
assert(
  syncReset.status === 409 &&
    syncReset.json?.error?.code === 'reset_required' &&
    syncReset.json?.error?.reset_scope === 'sync',
  `control trim must produce reset_required/sync, got ${syncReset.status} ${syncReset.text}`,
);

// Room change log prefix trim during after_change paging.
const roomId = await createRoom(owner, member);
const history = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=1`,
  owner.token,
);
assert(history.status === 200, `history failed ${history.status}`);
const baseline = history.json.change_token;
for (let index = 0; index < 5; index += 1) {
  const sent = await request(
    collaborationBase,
    'POST',
    `/v1/rooms/${roomId}/messages`,
    owner.token,
    {
      client_msg_id: `trim-${index}-${crypto.randomBytes(4).toString('hex')}`,
      content_type: 'text/plain',
      content: `trim message ${index}`,
    },
  );
  assert(sent.status === 200, `send failed ${sent.status}`);
}
const afterFirst = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(baseline)}&limit=1`,
  owner.token,
);
assert(afterFirst.status === 200, `after_change first failed ${afterFirst.status} ${afterFirst.text}`);
assert(afterFirst.json.has_more, 'after_change should have more for trim setup');
sql(`DELETE FROM room_events WHERE room_id = '${roomId}' AND change_seq <= 2`);
const afterReset = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(afterFirst.json.next)}&limit=1`,
  owner.token,
);
assert(
  afterReset.status === 409 &&
    afterReset.json?.error?.code === 'reset_required' &&
    afterReset.json?.error?.reset_scope === 'room',
  `room trim must produce reset_required/room, got ${afterReset.status} ${afterReset.text}`,
);

console.log(
  JSON.stringify(
    {
      control_trim_reset_scope: syncReset.json.error.reset_scope,
      room_trim_reset_scope: afterReset.json.error.reset_scope,
      control_trim_http_status: syncReset.status,
      room_trim_http_status: afterReset.status,
    },
    null,
    2,
  ),
);
