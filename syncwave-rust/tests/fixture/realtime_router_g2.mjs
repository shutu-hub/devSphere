// G2 real Router membership/event-minimization fixture.
// Real PostgreSQL/Redis/NATS JetStream/Outbox Worker/Router/two Gateways:
// - only member-set changes write one room-level room.member.changed;
// - role/mute/transfer/profile/mute-all write no Outbox event;
// - role=admin snapshot deserialization does not break routing;
// - a removed member stops receiving despite a live socket;
// - disband writes one member.changed and the real snapshot returns empty
//   members + current acl_version;
// - replaying a real committed message.created event after disband must not
//   reach any former member through the real Router/Gateway path.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayA = process.env.SYNCWAVE_REALTIME_GATEWAY_A ?? 'ws://127.0.0.1:17003';
const gatewayB = process.env.SYNCWAVE_REALTIME_GATEWAY_B ?? 'ws://127.0.0.1:17004';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const PG_CONTAINER = 'syncwave-s1-20261215-postgres-1';

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function envValue(fileName, key) {
  const contents = fs.readFileSync(path.join(repoRoot, 'syncwave-rust', fileName), 'utf8');
  const line = contents.split(/\r?\n/).find(candidate => candidate.startsWith(`${key}=`));
  assert(line, `missing local env key ${key} in ${fileName}`);
  return line.slice(key.length + 1);
}

function sql(statement) {
  const adminPassword = envValue('.env', 'PG_ADMIN_PASSWORD');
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
      PG_CONTAINER,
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
    signal: AbortSignal.timeout(30_000),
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
    device: { name: 'G2 router', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, username, token: loggedIn.json.access_token };
}

function openSocket(account, gateway, label) {
  return new Promise(async (resolve, reject) => {
    try {
      const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
      assert(issued.status === 200, `ws ticket failed ${issued.status}`);
      const socket = new WebSocket(
        `${gateway}/ws?ticket=${encodeURIComponent(issued.json.ticket)}`,
        [WS_SUBPROTOCOL],
      );
      const frames = [];
      let closed = null;
      let protocolError = null;
      socket.addEventListener('open', () => {
        if (socket.protocol !== WS_SUBPROTOCOL) {
          protocolError = `negotiated subprotocol ${socket.protocol}`;
        }
      });
      socket.addEventListener('message', event => {
        try {
          frames.push(JSON.parse(event.data));
        } catch {
          frames.push({ type: '__invalid_json__', version: null });
        }
      });
      socket.addEventListener('close', event => {
        closed = { code: event.code, reason: event.reason };
      });
      socket.addEventListener('error', () => reject(new Error(`${label} WebSocket error`)));
      socket.addEventListener('open', () =>
        resolve({
          label,
          socket,
          frames,
          closed: () => closed,
          protocolError: () => protocolError,
          async waitFor(predicate, timeoutMs = 20_000) {
            const started = Date.now();
            while (Date.now() - started < timeoutMs) {
              if (protocolError) throw new Error(`${label}: ${protocolError}`);
              const found = frames.find(predicate);
              if (found) return found;
              if (closed) throw new Error(`${label} closed ${closed.code}`);
              await new Promise(done => setTimeout(done, 25));
            }
            throw new Error(`${label} timed out waiting for frame`);
          },
          async assertNoFrame(predicate, windowMs = 1_500) {
            const started = Date.now();
            while (Date.now() - started < windowMs) {
              if (frames.some(predicate)) {
                throw new Error(`${label} unexpectedly received a matching frame`);
              }
              if (closed) throw new Error(`${label} closed ${closed.code}`);
              await new Promise(done => setTimeout(done, 25));
            }
          },
        }),
      );
    } catch (error) {
      reject(error);
    }
  });
}

const owner = await user('rgo');
const adminUser = await user('rga');
const member2 = await user('rgm');
await makeFriends(collaborationBase, owner, adminUser);
await makeFriends(collaborationBase, owner, member2);

const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `G2 router ${Date.now()}`,
  member_ids: [adminUser.id],
});
assert(created.status === 201, `group create failed ${created.status}`);
const roomId = created.json.id;

const ownerWs = await openSocket(owner, gatewayA, 'owner@A');
const adminWs = await openSocket(adminUser, gatewayB, 'admin@B');
const member2Ws = await openSocket(member2, gatewayA, 'member2@A');
const readyFrames = await Promise.all(
  [ownerWs, adminWs, member2Ws].map(client =>
    client.waitFor(frame => frame.type === 'connection.ready'),
  ),
);
for (const ready of readyFrames) {
  if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
}

async function sendViaWs(client, requestId, content) {
  const clientMsgId = `g2r-${requestId}-${crypto.randomBytes(6).toString('hex')}`;
  client.socket.send(
    JSON.stringify({
      type: 'message.send',
      version: 3,
      request_id: requestId,
      room_id: roomId,
      client_msg_id: clientMsgId,
      content_type: 'text/plain',
      content,
    }),
  );
  return client.waitFor(
    frame => frame.type === 'message.persisted' && frame.request_id === requestId,
  );
}

async function deliveredTo(client, persisted, timeoutMs = 15_000) {
  await client.waitFor(
    frame =>
      frame.type === 'message.created' && frame.data?.message_id === persisted.message_id,
    timeoutMs,
  );
}

async function roomDetail(account) {
  const response = await request(
    collaborationBase,
    'GET',
    `/v1/rooms/${roomId}`,
    account.token,
  );
  assert(response.status === 200, `get room failed ${response.status}`);
  return response.json;
}

async function members(account) {
  const response = await request(
    collaborationBase,
    'GET',
    `/v1/rooms/${roomId}/members?limit=100`,
    account.token,
  );
  assert(response.status === 200, `list members failed ${response.status}`);
  return response.json;
}

function outboxSummary() {
  const raw = sql(
    `SELECT COALESCE(jsonb_object_agg(event_type, cnt), '{}'::jsonb) FROM ( \
       SELECT event_type, count(*)::int AS cnt FROM outbox_events \
       WHERE aggregate_id = '${roomId}' GROUP BY event_type) grouped`,
  );
  return JSON.parse(raw);
}

function outboxSummaryKey() {
  return JSON.stringify(outboxSummary());
}

function memberChangedEvents() {
  const raw = sql(
    `SELECT COALESCE(jsonb_agg(jsonb_build_object( \
       'aggregate_version', aggregate_version, \
       'operation', payload->>'operation', \
       'status', payload->>'status' \
     ) ORDER BY id), '[]'::jsonb) FROM outbox_events \
     WHERE aggregate_id = '${roomId}' AND event_type = 'room.member.changed'`,
  );
  return JSON.parse(raw);
}

function outboxStatusCounts() {
  const raw = sql(
    `SELECT COALESCE(jsonb_object_agg(status, cnt), '{}'::jsonb) FROM ( \
       SELECT status, count(*)::int AS cnt FROM outbox_events \
       WHERE aggregate_id = '${roomId}' GROUP BY status) grouped`,
  );
  return JSON.parse(raw);
}

async function waitOutboxDrained(timeoutMs = 20_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const counts = outboxStatusCounts();
    if (!counts.failed && !counts.pending) return counts;
    await new Promise(done => setTimeout(done, 100));
  }
  throw new Error(`outbox did not drain for room (status: ${JSON.stringify(outboxStatusCounts())})`);
}

assert((await roomDetail(owner)).acl_version === 1, 'initial acl_version');
assert(Object.keys(outboxSummary()).sort().join(',') === 'room.created', 'only room.created initially');
assert(memberChangedEvents().length === 0, 'group create must not write member.changed');

// Baseline message routing to current members only.
const m1 = await sendViaWs(ownerWs, 'rg-m1', 'before admin role');
await deliveredTo(ownerWs, m1);
await deliveredTo(adminWs, m1);
await member2Ws.assertNoFrame(
  frame => frame.type === 'message.created' && frame.data?.message_id === m1.message_id,
  900,
);

// Role promotion: no member-set Outbox; Router must still parse role=admin.
const beforeRole = await members(owner);
const adminMember = beforeRole.items.find(item => item.user_id === adminUser.id);
assert(adminMember?.role === 'member', 'admin starts as member');
const outboxBeforeRole = outboxSummaryKey();
const roleChange = await request(
  collaborationBase,
  'PATCH',
  `/v1/rooms/${roomId}/members/${adminUser.id}/role`,
  owner.token,
  { role: 'admin', expected_epoch: adminMember.membership_epoch },
);
assert(roleChange.status === 200 && roleChange.json.role === 'admin', 'role promotion');
assert(memberChangedEvents().length === 0, 'role change must not write member.changed');
assert(outboxSummaryKey() === outboxBeforeRole, 'role change must not write any Outbox event');
await new Promise(done => setTimeout(done, 200));
const adminRoleDetail = await roomDetail(adminUser);
assert(adminRoleDetail.membership.role === 'admin', 'room detail role admin');

const m2 = await sendViaWs(ownerWs, 'rg-m2', 'after admin role');
await deliveredTo(ownerWs, m2);
await deliveredTo(adminWs, m2);
await member2Ws.assertNoFrame(
  frame => frame.type === 'message.created' && frame.data?.message_id === m2.message_id,
  900,
);

// Profile changes use profile_version only; no Outbox and no acl change.
const beforeProfile = await roomDetail(owner);
const outboxBeforeProfile = outboxSummaryKey();
const profile = await request(collaborationBase, 'PATCH', `/v1/rooms/${roomId}`, owner.token, {
  expected_profile_version: beforeProfile.profile_version,
  name: `G2 router renamed ${Date.now()}`,
});
assert(profile.status === 200, `profile update failed ${profile.status}`);
assert(profile.json.profile_version === beforeProfile.profile_version + 1, 'profile version');
assert(profile.json.acl_version === beforeProfile.acl_version, 'profile change must not bump acl');
assert(memberChangedEvents().length === 0, 'profile change must not write member.changed');
assert(outboxSummaryKey() === outboxBeforeProfile, 'profile change must not write any Outbox event');

// Invite member2: exactly one room-level member.changed.
const added = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: member2.id },
);
assert(added.status === 201, `invite member2 failed ${added.status}`);
const member2Epoch = added.json.membership_epoch;
assert(memberChangedEvents().length === 1, 'invite writes exactly one member.changed');
const inviteEventTypeCounts = outboxSummary();
assert(inviteEventTypeCounts['room.member.changed'] === 1, 'invite outbox count');
const eventTypes = Object.keys(inviteEventTypeCounts).sort();
assert(
  eventTypes.every(type =>
    ['room.created', 'room.member.changed', 'message.created', 'message.updated'].includes(type),
  ),
  `unexpected G2 Outbox event types: ${eventTypes.join(',')}`,
);

const m3 = await sendViaWs(ownerWs, 'rg-m3', 'member2 joined');
await deliveredTo(ownerWs, m3);
await deliveredTo(adminWs, m3);
await deliveredTo(member2Ws, m3);

// mute_all: no Outbox; normal member send rejected, owner/admin still send and
// messages still route.
const beforeMuteAll = await roomDetail(owner);
const outboxBeforeMuteAll = outboxSummaryKey();
const muteAllOn = await request(
  collaborationBase,
  'PUT',
  `/v1/rooms/${roomId}/mute-all`,
  owner.token,
  { mute_all: true, expected_acl_version: beforeMuteAll.acl_version },
);
assert(muteAllOn.status === 200 && muteAllOn.json.mute_all === true, 'mute_all on');
assert(muteAllOn.json.acl_version === beforeMuteAll.acl_version + 1, 'mute_all acl bump');
assert(memberChangedEvents().length === 1, 'mute_all must not write member.changed');
assert(outboxSummaryKey() === outboxBeforeMuteAll, 'mute_all must not write any Outbox event');
const muteAllRequestId = `rg-mute-all-${crypto.randomBytes(4).toString('hex')}`;
member2Ws.socket.send(
  JSON.stringify({
    type: 'message.send',
    version: 3,
    request_id: muteAllRequestId,
    room_id: roomId,
    client_msg_id: `g2r-muteall-${crypto.randomBytes(6).toString('hex')}`,
    content_type: 'text/plain',
    content: 'must be rejected by mute_all',
  }),
);
const muteAllError = await member2Ws.waitFor(
  frame => frame.type === 'error' && frame.request_id === muteAllRequestId,
);
assert(muteAllError.code === 'mute_all_active', `mute_all error ${muteAllError.code}`);
const m4 = await sendViaWs(adminWs, 'rg-m4', 'admin sends under mute_all');
await deliveredTo(ownerWs, m4);
await deliveredTo(adminWs, m4);
await deliveredTo(member2Ws, m4);

// Personal mute: no Outbox; member2 new key rejected; router still routes.
const beforePersonalMute = await roomDetail(owner);
const outboxBeforePersonalMute = outboxSummaryKey();
const mutedUntil = new Date(Date.now() + 3_600_000).toISOString();
const personalMute = await request(
  collaborationBase,
  'PATCH',
  `/v1/rooms/${roomId}/members/${member2.id}`,
  owner.token,
  { muted_until: mutedUntil, expected_epoch: member2Epoch },
);
assert(personalMute.status === 200, `personal mute failed ${personalMute.status}`);
assert(memberChangedEvents().length === 1, 'personal mute must not write member.changed');
assert(
  outboxSummaryKey() === outboxBeforePersonalMute,
  'personal mute must not write any Outbox event',
);
const personalMuteRequestId = `rg-muted-${crypto.randomBytes(4).toString('hex')}`;
member2Ws.socket.send(
  JSON.stringify({
    type: 'message.send',
    version: 3,
    request_id: personalMuteRequestId,
    room_id: roomId,
    client_msg_id: `g2r-muted-${crypto.randomBytes(6).toString('hex')}`,
    content_type: 'text/plain',
    content: 'must be rejected by personal mute',
  }),
);
const personalMuteError = await member2Ws.waitFor(
  frame => frame.type === 'error' && frame.request_id === personalMuteRequestId,
);
assert(personalMuteError.code === 'muted', `personal mute error ${personalMuteError.code}`);
const m5 = await sendViaWs(ownerWs, 'rg-m5', 'owner sends after personal mute');
await deliveredTo(ownerWs, m5);
await deliveredTo(adminWs, m5);
await deliveredTo(member2Ws, m5);

const outboxBeforeMuteAllOff = outboxSummaryKey();
const muteAllOff = await request(
  collaborationBase,
  'PUT',
  `/v1/rooms/${roomId}/mute-all`,
  owner.token,
  { mute_all: false, expected_acl_version: (await roomDetail(owner)).acl_version },
);
assert(muteAllOff.status === 200 && muteAllOff.json.mute_all === false, 'mute_all off');
assert(memberChangedEvents().length === 1, 'mute_all off must not write member.changed');
assert(outboxSummaryKey() === outboxBeforeMuteAllOff, 'mute_all off must not write any Outbox event');

// Owner transfer: no member-set Outbox; Router snapshot is still valid.
const beforeTransfer = await roomDetail(owner);
const outboxBeforeTransfer = outboxSummaryKey();
const transfer = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/owner-transfer`,
  owner.token,
  { target_user_id: adminUser.id, expected_acl_version: beforeTransfer.acl_version },
);
assert(transfer.status === 200, `owner transfer failed ${transfer.status}`);
assert(memberChangedEvents().length === 1, 'transfer must not write member.changed');
assert(outboxSummaryKey() === outboxBeforeTransfer, 'transfer must not write any Outbox event');
const newOwnerDetail = await roomDetail(adminUser);
assert(newOwnerDetail.membership.role === 'owner', 'new owner role');
const oldOwnerDetail = await roomDetail(owner);
assert(oldOwnerDetail.membership.role === 'member', 'old owner demoted to member');

const m6 = await sendViaWs(adminWs, 'rg-m6', 'new owner sends');
await deliveredTo(ownerWs, m6);
await deliveredTo(adminWs, m6);
await deliveredTo(member2Ws, m6);

// Remove member2: exactly one more member.changed; the live removed socket
// must stop receiving routed messages.
const outboxBeforeRemove = outboxSummary();
const removed = await request(
  collaborationBase,
  'DELETE',
  `/v1/rooms/${roomId}/members/${member2.id}?expected_epoch=${member2Epoch}`,
  adminUser.token,
);
assert(removed.status === 204, `remove member2 failed ${removed.status}`);
assert(memberChangedEvents().length === 2, 'remove writes exactly one member.changed');
const outboxAfterRemove = outboxSummary();
assert(
  outboxAfterRemove['room.member.changed'] === outboxBeforeRemove['room.member.changed'] + 1,
  'remove writes one member.changed row',
);
assert(
  outboxAfterRemove['message.created'] === outboxBeforeRemove['message.created'],
  'remove must not write message events',
);
const m7 = await sendViaWs(adminWs, 'rg-m7', 'after member2 removed');
await deliveredTo(ownerWs, m7);
await deliveredTo(adminWs, m7);
await member2Ws.assertNoFrame(
  frame => frame.type === 'message.created' && frame.data?.message_id === m7.message_id,
  1_800,
);

// Disband: one room-level member.changed (operation disbanded) + control flow;
// snapshot returns empty members and the current acl_version.
const beforeDisband = await roomDetail(adminUser);
const disband = await request(
  collaborationBase,
  'DELETE',
  `/v1/rooms/${roomId}?expected_acl_version=${beforeDisband.acl_version}`,
  adminUser.token,
);
assert(disband.status === 204, `disband failed ${disband.status}`);
const changedEvents = memberChangedEvents();
assert(changedEvents.length === 3, `disband writes exactly one member.changed, got ${changedEvents.length}`);
const disbandEvent = changedEvents[2];
assert(disbandEvent.operation === 'disbanded', 'disband operation');
assert(disbandEvent.status === 'disbanded', 'disband payload status');
assert(
  disbandEvent.aggregate_version === beforeDisband.acl_version + 1,
  'disband aggregate_version equals new acl',
);
const finalEventTypes = Object.keys(outboxSummary()).sort();
// im-files: disband also writes the expected Files lifecycle event
// `file.scope.released` (served through the Files reference stream, not the
// collaboration stream). Router still consumes only the four collaboration
// events and must never forward Files events as WS frames.
assert(
  finalEventTypes.every(type =>
    [
      'room.created',
      'room.member.changed',
      'message.created',
      'message.updated',
      'file.scope.released',
    ].includes(type),
  ),
  `unexpected Outbox event types: ${finalEventTypes.join(',')}`,
);
assert(
  finalEventTypes.includes('file.scope.released'),
  `disband must write file.scope.released, got ${finalEventTypes.join(',')}`,
);

const serviceToken = envValue(
  'collaboration.local.env',
  'SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN',
);
const snapshot = await fetch(
  `${collaborationBase}/internal/v1/rooms/${roomId}/membership-snapshot`,
  { headers: { Accept: 'application/json', Authorization: `Bearer ${serviceToken}` } },
).then(async response => ({
  status: response.status,
  json: await response.json().catch(() => null),
}));
assert(snapshot.status === 200, `disband snapshot status ${snapshot.status}`);
assert(snapshot.json.room_id === roomId, 'snapshot room id');
assert(snapshot.json.acl_version === beforeDisband.acl_version + 1, 'snapshot current acl');
assert(Array.isArray(snapshot.json.members) && snapshot.json.members.length === 0, 'snapshot empty members');

// Wait until every outbox row for the room is published, then give the router
// time to process the disband member.changed snapshot refresh.
await waitOutboxDrained();
await new Promise(done => setTimeout(done, 5_000));

// Replay a real committed message.created event (same payload, new Outbox row)
// after the disband member.changed. A stale membership cache would deliver it;
// the hardened Router must fetch the disbanded empty snapshot and route nothing.
const frameCountsBefore = new Map(
  [ownerWs, adminWs, member2Ws].map(client => [
    client.label,
    {
      created: client.frames.filter(frame => frame.type === 'message.created').length,
      matchingM7: client.frames.filter(
        frame => frame.type === 'message.created' && frame.data?.message_id === m7.message_id,
      ).length,
    },
  ]),
);
const replayId = (9223372036854775807n - BigInt(crypto.randomInt(1, 1_000_000))).toString();
const inserted = sql(
  `WITH source AS ( \
     SELECT * FROM outbox_events WHERE aggregate_id = '${roomId}' \
       AND event_type = 'message.created' AND aggregate_version = ${m7.room_seq} \
     ORDER BY id LIMIT 1 \
   ) \
   INSERT INTO outbox_events \
     (id, event_type, schema_version, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, status, attempts, available_at) \
   SELECT ${replayId}, source.event_type, source.schema_version, source.aggregate_type, \
          source.aggregate_id, source.aggregate_version, source.trace_id, source.payload, \
          'pending', 0, now() \
   FROM source RETURNING id`,
);
const insertedId = inserted.split(/\r?\n/)[0].trim();
assert(insertedId === replayId, `replay outbox row insert failed: ${insertedId}`);
const replayStarted = Date.now();
let replayPublished = false;
while (Date.now() - replayStarted < 20_000) {
  const status = sql(`SELECT status FROM outbox_events WHERE id = '${replayId}'`);
  if (status === 'published') {
    replayPublished = true;
    break;
  }
  if (status === 'failed') throw new Error('replay outbox row failed');
  await new Promise(done => setTimeout(done, 100));
}
assert(replayPublished, 'replayed message.created event was not published');
await new Promise(done => setTimeout(done, 2_500));
for (const client of [ownerWs, adminWs, member2Ws]) {
  const before = frameCountsBefore.get(client.label);
  const created = client.frames.filter(frame => frame.type === 'message.created').length;
  const matchingM7 = client.frames.filter(
    frame => frame.type === 'message.created' && frame.data?.message_id === m7.message_id,
  ).length;
  assert(created === before.created, `${client.label} received replayed disbanded message`);
  assert(matchingM7 === before.matchingM7, `${client.label} matching replay count changed`);
}
for (const client of [ownerWs, adminWs, member2Ws]) {
  assert(
    client.frames.every(frame => frame.version === 3),
    `${client.label} must only receive v3 frames`,
  );
  assert(
    client.socket.protocol === WS_SUBPROTOCOL,
    `${client.label} must negotiate ${WS_SUBPROTOCOL}`,
  );
  assert(
    client.frames.every(frame => !frame.type.startsWith('file.')),
    `${client.label} must never receive Files events as WS frames`,
  );
}

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      ws_v3_frames_only: true,
      outbox_event_types: finalEventTypes,
      member_changed_events: changedEvents,
      no_outbox_for_role_mute_transfer_profile_mute_all: true,
      admin_role_snapshot_routed: true,
      removed_member_still_connected: member2Ws.closed() === null,
      removed_member_stopped: true,
      disband_snapshot: {
        status: snapshot.status,
        acl_version: snapshot.json.acl_version,
        members: snapshot.json.members.length,
      },
      replay_after_disband: {
        outbox_row_published: replayPublished,
        no_route_to_former_members: true,
      },
    },
    null,
    2,
  ),
);

for (const client of [ownerWs, adminWs, member2Ws]) {
  client.socket.close(1000, 'G2 router probe complete');
}
await new Promise(done => setTimeout(done, 300));
