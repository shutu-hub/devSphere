// S3 real HTTP budget against the running Collaboration service and real Identity.
// It creates no mock data; all users, tokens, rooms and messages use the real services.
import crypto from 'node:crypto';

const identityBase =
  process.env.SYNCWAVE_BUDGET_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_BUDGET_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const realtimeToken = process.env.SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN;
if (!realtimeToken) throw new Error('missing realtime caller token environment');

const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(9).toString('hex')}`;

async function jsonRequest(base, method, path, token, body) {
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
  return { status: response.status, json };
}

// G2: direct rooms, group initial members and invitations require a current friendship.
// Establish it through the real public contact write APIs (never SQL, never a gate bypass).
async function ensureFriends(requester, target) {
  const sent = await jsonRequest(collaborationBase, 'POST', '/v1/contacts/requests', requester.token, {
    target_id: target.id,
  });
  if (sent.status !== 200 && sent.status !== 201) {
    throw new Error(
      `friend request ${requester.id} -> ${target.id} failed: ${sent.status} ${sent.json?.error?.code ?? ''}`,
    );
  }
  const outcome = sent.json?.outcome;
  if (outcome === 'accepted' || outcome === 'already_friends') return sent.json;
  const request = sent.json?.request;
  if (request?.status === 'accepted') return sent.json;
  if (!request?.id) throw new Error(`friend request returned unexpected outcome: ${outcome}`);
  const accepted = await jsonRequest(
    collaborationBase,
    'POST',
    `/v1/contacts/requests/${request.id}/accept`,
    target.token,
  );
  if (accepted.status !== 200) {
    throw new Error(
      `friend accept ${target.id} failed: ${accepted.status} ${accepted.json?.error?.code ?? ''}`,
    );
  }
  return accepted.json;
}

async function registerUser(prefix, login) {
  const username = unique(prefix);
  const registered = await jsonRequest(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) {
    throw new Error(`register ${prefix} failed: ${registered.status}`);
  }
  if (!login) return { id: registered.json.user.id, username };
  const loggedIn = await jsonRequest(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S3 budget', platform: 'test' },
  });
  if (loggedIn.status !== 200) {
    throw new Error(`login ${prefix} failed: ${loggedIn.status}`);
  }
  return {
    id: loggedIn.json.user.id,
    username,
    token: loggedIn.json.access_token,
  };
}

function quantile(sorted, q) {
  if (sorted.length === 0) return 0;
  const index = Math.min(sorted.length - 1, Math.max(0, Math.ceil(q * sorted.length) - 1));
  return Number(sorted[index].toFixed(3));
}

const stats = new Map();

function record(name, status, millis) {
  let entry = stats.get(name);
  if (!entry) {
    entry = { attempts: 0, accepted: 0, rejected: 0, statuses: {}, latencies: [] };
    stats.set(name, entry);
  }
  entry.attempts += 1;
  entry.statuses[status] = (entry.statuses[status] ?? 0) + 1;
  entry.latencies.push(millis);
  return entry;
}

async function measured(name, expectedStatuses, operation) {
  const started = performance.now();
  const result = await operation();
  const millis = performance.now() - started;
  const entry = record(name, result.status, millis);
  if (!expectedStatuses.includes(result.status)) {
    entry.rejected += 1;
    throw new Error(`${name} returned ${result.status}: ${JSON.stringify(result.json)}`);
  }
  entry.accepted += 1;
  return result;
}

function summarizeStats() {
  return Object.fromEntries(
    [...stats.entries()].map(([name, entry]) => {
      const sorted = [...entry.latencies].sort((left, right) => left - right);
      return [
        name,
        {
          attempts: entry.attempts,
          accepted: entry.accepted,
          rejected: entry.rejected,
          statuses: entry.statuses,
          p50_ms: quantile(sorted, 0.5),
          p95_ms: quantile(sorted, 0.95),
          p99_ms: quantile(sorted, 0.99),
        },
      ];
    }),
  );
}

const owner = await registerUser('bdo', true);
const baseMember = await registerUser('bdm', true);
const targets = [];
for (let index = 0; index < 10; index += 1) {
  targets.push(await registerUser(`bdt${index}`, true));
}
const outsider = await registerUser('bdx', false);

// G2 gate probe: a direct room for non-friends must be rejected before friendship setup.
const directGate = await jsonRequest(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'direct',
  member_ids: [targets[0].id],
});
if (directGate.status !== 403 || directGate.json?.error?.code !== 'friendship_required') {
  throw new Error(
    `direct friendship gate failed: ${directGate.status} ${directGate.json?.error?.code ?? ''}`,
  );
}

// Real friendships: owner-baseMember for direct room/group initial member; owner-targets for invitations.
await ensureFriends(owner, baseMember);
for (const target of targets) {
  await ensureFriends(owner, target);
}

// POST /v1/rooms: 20 group creations and 20 direct calls for the same unordered pair.
let mainGroupId;
for (let index = 0; index < 20; index += 1) {
  const created = await measured('rooms.create.group', [201], () =>
    jsonRequest(collaborationBase, 'POST', '/v1/rooms', owner.token, {
      type: 'group',
      name: `S3 budget group ${index}`,
      member_ids: [baseMember.id],
    }),
  );
  if (
    created.json.status !== 'active' ||
    created.json.acl_version !== 1 ||
    created.json.profile_version !== 1 ||
    created.json.membership?.role !== 'owner' ||
    created.json.announcement !== ''
  ) {
    throw new Error(`group create G2 shape mismatch: ${JSON.stringify(created.json)}`);
  }
  if (index === 0) mainGroupId = created.json.id;
}
// A non-friend cannot be invited even by the owner.
const nonFriendInvite = await jsonRequest(
  collaborationBase,
  'POST',
  `/v1/rooms/${mainGroupId}/members`,
  owner.token,
  { user_id: outsider.id },
);
if (nonFriendInvite.status !== 403 || nonFriendInvite.json?.error?.code !== 'friendship_required') {
  throw new Error(
    `invite friendship gate failed: ${nonFriendInvite.status} ${nonFriendInvite.json?.error?.code ?? ''}`,
  );
}
for (let index = 0; index < 20; index += 1) {
  const direct = await measured('rooms.create.direct', [200, 201], () =>
    jsonRequest(collaborationBase, 'POST', '/v1/rooms', owner.token, {
      type: 'direct',
      member_ids: [baseMember.id],
    }),
  );
  if (direct.json.status !== 'active' || direct.json.membership?.role !== 'member') {
    throw new Error(`direct room G2 shape mismatch: ${JSON.stringify(direct.json)}`);
  }
}

for (let index = 0; index < 20; index += 1) {
  await measured('rooms.list', [200], () =>
    jsonRequest(collaborationBase, 'GET', '/v1/rooms', owner.token),
  );
  await measured('rooms.detail', [200], () =>
    jsonRequest(collaborationBase, 'GET', `/v1/rooms/${mainGroupId}`, owner.token),
  );
  await measured('rooms.members.list', [200], () =>
    jsonRequest(
      collaborationBase,
      'GET',
      `/v1/rooms/${mainGroupId}/members`,
      owner.token,
    ),
  );
}

// 20 add/remove cycles each, using 10 real target users.
for (let index = 0; index < 20; index += 1) {
  const target = targets[index % targets.length];
  const added = await measured('rooms.members.add', [201], () =>
    jsonRequest(collaborationBase, 'POST', `/v1/rooms/${mainGroupId}/members`, owner.token, {
      user_id: target.id,
    }),
  );
  await measured('rooms.members.remove', [204], () =>
    jsonRequest(
      collaborationBase,
      'DELETE',
      `/v1/rooms/${mainGroupId}/members/${target.id}?expected_epoch=${added.json.membership_epoch}`,
      owner.token,
    ),
  );
}

// 20 mute updates on one real active member, then remove it.
const muteTarget = targets[0];
const addedForMute = await measured('rooms.members.add', [201], () =>
  jsonRequest(collaborationBase, 'POST', `/v1/rooms/${mainGroupId}/members`, owner.token, {
    user_id: muteTarget.id,
  }),
);
const epochForMute = addedForMute.json.membership_epoch;
for (let index = 0; index < 20; index += 1) {
  await measured('rooms.members.mute', [200], () =>
    jsonRequest(
      collaborationBase,
      'PATCH',
      `/v1/rooms/${mainGroupId}/members/${muteTarget.id}`,
      owner.token,
      {
        muted_until:
          index % 2 === 0
            ? new Date(Date.now() + 5 * 60 * 1000).toISOString()
            : null,
        expected_epoch: epochForMute,
      },
    ),
  );
}
await measured('rooms.members.remove', [204], () =>
  jsonRequest(
    collaborationBase,
    'DELETE',
    `/v1/rooms/${mainGroupId}/members/${muteTarget.id}?expected_epoch=${epochForMute}`,
    owner.token,
  ),
);

// 20 external sends, 20 history calls, and 20 monotonic reads.
for (let index = 0; index < 20; index += 1) {
  const sent = await measured('messages.send', [200], () =>
    jsonRequest(
      collaborationBase,
      'POST',
      `/v1/rooms/${mainGroupId}/messages`,
      owner.token,
      {
        client_msg_id: `budget-ext-${index}`,
        content_type: 'text/plain',
        content: `external ${index}`,
      },
    ),
  );
  if (sent.json.room_seq !== index + 1) {
    throw new Error(`external room_seq expected ${index + 1}, got ${sent.json.room_seq}`);
  }
}
for (let index = 0; index < 20; index += 1) {
  await measured('messages.history', [200], () =>
    jsonRequest(
      collaborationBase,
      'GET',
      `/v1/rooms/${mainGroupId}/messages?limit=10`,
      baseMember.token,
    ),
  );
}
for (let index = 0; index < 20; index += 1) {
  await measured('rooms.read', [200], () =>
    jsonRequest(collaborationBase, 'PUT', `/v1/rooms/${mainGroupId}/read`, baseMember.token, {
      last_read_seq: index + 1,
    }),
  );
}

// 20 internal sends and 20 internal reads with the real Realtime caller token.
for (let index = 0; index < 20; index += 1) {
  const sent = await measured('internal.messages.send', [200], () =>
    jsonRequest(
      collaborationBase,
      'POST',
      `/internal/v1/rooms/${mainGroupId}/messages`,
      realtimeToken,
      {
        user_id: owner.id,
        client_msg_id: `budget-int-${index}`,
        content_type: 'text/plain',
        content: `internal ${index}`,
      },
    ),
  );
  if (sent.json.room_seq !== index + 21) {
    throw new Error(`internal room_seq expected ${index + 21}, got ${sent.json.room_seq}`);
  }
}
for (let index = 0; index < 20; index += 1) {
  await measured('internal.rooms.read', [200], () =>
    jsonRequest(
      collaborationBase,
      'PUT',
      `/internal/v1/rooms/${mainGroupId}/read`,
      realtimeToken,
      { user_id: baseMember.id, last_read_seq: 21 + index },
    ),
  );
}

const tiers = [];

async function concurrentSameKey(workers) {
  const key = `budget-same-${workers}`;
  const perWorker = 100 / workers;
  const runs = Array.from({ length: workers }, async () => {
    const results = [];
    for (let index = 0; index < perWorker; index += 1) {
      results.push(
        await jsonRequest(
          collaborationBase,
          'POST',
          `/v1/rooms/${mainGroupId}/messages`,
          owner.token,
          {
            client_msg_id: key,
            content_type: 'text/plain',
            content: 'same key',
          },
        ),
      );
    }
    return results;
  });
  const results = (await Promise.all(runs)).flat();
  const failures = results.filter(result => result.status !== 200).length;
  const ids = new Set(results.filter(r => r.status === 200).map(r => r.json.message_id));
  const seqs = new Set(results.filter(r => r.status === 200).map(r => r.json.room_seq));
  const ok = failures === 0 && ids.size === 1 && seqs.size === 1;
  tiers.push({
    operation: 'message.send.same_key',
    workers,
    attempts: results.length,
    successes: results.length - failures,
    unexpected: failures,
    unique_message_ids: ids.size,
    unique_room_seqs: seqs.size,
    ok,
  });
  if (!ok) throw new Error(`same-key tier ${workers} failed`);
}

async function concurrentRoomSeq(workers) {
  const perWorker = 100 / workers;
  const runs = Array.from({ length: workers }, async (_, worker) => {
    const results = [];
    for (let index = 0; index < perWorker; index += 1) {
      const key = `budget-seq-${workers}-${worker}-${index}`;
      results.push(
        await jsonRequest(
          collaborationBase,
          'POST',
          `/v1/rooms/${mainGroupId}/messages`,
          owner.token,
          {
            client_msg_id: key,
            content_type: 'text/plain',
            content: key,
          },
        ),
      );
    }
    return results;
  });
  const results = (await Promise.all(runs)).flat();
  const failures = results.filter(result => result.status !== 200).length;
  const seqs = results.filter(result => result.status === 200).map(result => result.json.room_seq);
  const unique = new Set(seqs);
  const contiguous = seqs.length === 100 && unique.size === 100 && Math.max(...seqs) - Math.min(...seqs) + 1 === 100;
  const ok = failures === 0 && contiguous;
  tiers.push({
    operation: 'message.send.unique_keys',
    workers,
    attempts: results.length,
    successes: results.length - failures,
    unexpected: failures,
    unique_room_seqs: unique.size,
    contiguous_room_seqs: contiguous,
    ok,
  });
  if (!ok) throw new Error(`unique-key tier ${workers} failed`);
}

async function concurrentMemberChanges(workers) {
  const perWorker = 100 / workers;
  const runs = Array.from({ length: workers }, async (_, worker) => {
    const target = targets[worker];
    const results = { add: [], mute: [], remove: [] };
    for (let index = 0; index < perWorker; index += 1) {
      const added = await jsonRequest(
        collaborationBase,
        'POST',
        `/v1/rooms/${mainGroupId}/members`,
        owner.token,
        { user_id: target.id },
      );
      results.add.push(added.status);
      if (added.status !== 201) continue;
      const epoch = added.json.membership_epoch;
      const muted = await jsonRequest(
        collaborationBase,
        'PATCH',
        `/v1/rooms/${mainGroupId}/members/${target.id}`,
        owner.token,
        {
          muted_until: new Date(Date.now() + 5 * 60 * 1000).toISOString(),
          expected_epoch: epoch,
        },
      );
      results.mute.push(muted.status);
      if (muted.status !== 200) continue;
      const removed = await jsonRequest(
        collaborationBase,
        'DELETE',
        `/v1/rooms/${mainGroupId}/members/${target.id}?expected_epoch=${epoch}`,
        owner.token,
      );
      results.remove.push(removed.status);
    }
    return results;
  });
  const all = await Promise.all(runs);
  const add = all.flatMap(item => item.add);
  const mute = all.flatMap(item => item.mute);
  const remove = all.flatMap(item => item.remove);
  const ok =
    add.length === 100 &&
    mute.length === 100 &&
    remove.length === 100 &&
    add.every(status => status === 201) &&
    mute.every(status => status === 200) &&
    remove.every(status => status === 204);
  tiers.push({
    operation: 'member.add_mute_remove',
    workers,
    attempts_each: 100,
    add_successes: add.filter(status => status === 201).length,
    mute_successes: mute.filter(status => status === 200).length,
    remove_successes: remove.filter(status => status === 204).length,
    ok,
  });
  if (!ok) throw new Error(`member-change tier ${workers} failed`);
}

for (const workers of [1, 5, 10]) {
  await concurrentSameKey(workers);
  await concurrentRoomSeq(workers);
  await concurrentMemberChanges(workers);
}

const detail = await jsonRequest(
  collaborationBase,
  'GET',
  `/v1/rooms/${mainGroupId}`,
  owner.token,
);
const members = await jsonRequest(
  collaborationBase,
  'GET',
  `/v1/rooms/${mainGroupId}/members`,
  owner.token,
);
const terminal = {
  room_id: mainGroupId,
  last_seq: detail.json.last_seq,
  last_change_seq: detail.json.last_change_seq,
  acl_version: detail.json.acl_version,
  member_count: detail.json.member_count,
  active_members_visible: members.json.items.length,
  members_acl_version: members.json.acl_version,
  status: detail.json.status,
  profile_version: detail.json.profile_version,
  announcement: detail.json.announcement,
  expected_last_seq: 343,
};
const report = {
  timestamp: new Date().toISOString(),
  endpoints: summarizeStats(),
  concurrencyTiers: tiers,
  terminal,
};
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);

const minimums = [
  'rooms.create.group',
  'rooms.create.direct',
  'rooms.list',
  'rooms.detail',
  'rooms.members.list',
  'rooms.members.add',
  'rooms.members.remove',
  'rooms.members.mute',
  'messages.send',
  'messages.history',
  'rooms.read',
  'internal.messages.send',
  'internal.rooms.read',
];
const shortfalls = minimums.filter(name => (stats.get(name)?.attempts ?? 0) < 20);
const rejected = [...stats.entries()].filter(([, entry]) => entry.rejected > 0).map(([name]) => name);
if (
  shortfalls.length ||
  rejected.length ||
  !Number.isInteger(members.json.acl_version) ||
  members.json.acl_version !== detail.json.acl_version ||
  detail.json.status !== 'active' ||
  detail.json.profile_version !== 1 ||
  detail.json.announcement !== '' ||
  terminal.member_count !== 2 ||
  terminal.last_seq !== terminal.expected_last_seq ||
  terminal.active_members_visible !== 2 ||
  tiers.some(tier => !tier.ok)
) {
  console.error(JSON.stringify({ shortfalls, rejected, terminal }));
  process.exitCode = 1;
}
