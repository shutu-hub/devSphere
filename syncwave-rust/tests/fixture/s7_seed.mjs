// S7 deterministic real-data seed. Users, rooms and messages are created only
// through the real Identity/Collaboration HTTP APIs; SQL is read-only audit.
import fs from 'node:fs';
import path from 'node:path';
import {
  S7_ATTEMPT,
  collaborationBase,
  s7EvidenceRoot,
  assert,
  assertSnowflakeId,
  dataTagFor,
  loginUser,
  mapLimit,
  registerUser,
  request,
  runSql,
  sqlLiteral,
  sqlSnowflakeList,
  writeJson,
} from './s7_common.mjs';

const RUN_ID_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,31}$/;
const ATTEMPT_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,31}$/;
const seedConcurrency = Number(process.env.S7_SEED_CONCURRENCY ?? 4);
assert(
  Number.isInteger(seedConcurrency) && seedConcurrency >= 1 && seedConcurrency <= 10,
  'S7_SEED_CONCURRENCY must be an integer from 1 to 10',
);

function usage() {
  console.error(
    'usage: node s7_seed.mjs --run <run-id> --tier baseline|growth [--from-baseline]',
  );
}

function parseArgs(argv) {
  const args = {};
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === '--help' || argument === '-h') {
      args.help = true;
      continue;
    }
    if (argument === '--from-baseline') {
      args.fromBaseline = true;
      continue;
    }
    if (!argument.startsWith('--')) {
      throw new Error(`unknown argument: ${argument}`);
    }
    const key = argument.slice(2);
    const value = argv[index + 1];
    if (!value || value.startsWith('--')) {
      throw new Error(`missing value for --${key}`);
    }
    args[key] = value;
    index += 1;
  }
  return args;
}

function integerRange(start, endInclusive) {
  return Array.from({ length: endInclusive - start + 1 }, (_, offset) => start + offset);
}

function splitCounts(total, count) {
  if (count === 0) {
    assert(total === 0, 'cannot split positive total over zero rooms');
    return [];
  }
  const base = Math.floor(total / count);
  const remainder = total % count;
  return Array.from({ length: count }, (_, index) => base + (index < remainder ? 1 : 0));
}

function buildBaselineDefs(shortRun) {
  const defs = [];
  defs.push({
    globalIndex: 0,
    tier: 'baseline',
    type: 'group',
    name: `S7 ${shortRun} B hot100`,
    hot: true,
    ownerIndex: 0,
    requestedMemberIndices: integerRange(1, 99),
  });
  for (let index = 0; index < 80; index += 1) {
    const base = 100 + ((index * 4) % 100);
    defs.push({
      globalIndex: 1 + index,
      tier: 'baseline',
      type: 'group',
      name: `S7 ${shortRun} B g${String(index).padStart(3, '0')}`,
      hot: false,
      ownerIndex: index % 20,
      requestedMemberIndices: Array.from(
        { length: 4 },
        (_, offset) => 100 + ((base - 100 + offset) % 100),
      ),
    });
  }
  for (let index = 0; index < 19; index += 1) {
    defs.push({
      globalIndex: 81 + index,
      tier: 'baseline',
      type: 'direct',
      name: null,
      hot: false,
      ownerIndex: index,
      requestedMemberIndices: [100 + index],
    });
  }
  return defs;
}

function buildGrowthDefs(shortRun) {
  const defs = [];
  defs.push({
    globalIndex: 100,
    tier: 'growth',
    type: 'group',
    name: `S7 ${shortRun} G hot200`,
    hot: true,
    ownerIndex: 200,
    requestedMemberIndices: integerRange(201, 399),
  });
  for (let index = 0; index < 79; index += 1) {
    const base = (index * 4) % 200;
    defs.push({
      globalIndex: 101 + index,
      tier: 'growth',
      type: 'group',
      name: `S7 ${shortRun} G g${String(index).padStart(3, '0')}`,
      hot: false,
      ownerIndex: 200 + (index % 20),
      requestedMemberIndices: Array.from(
        { length: 4 },
        (_, offset) => (base + offset) % 200,
      ),
    });
  }
  for (let index = 0; index < 20; index += 1) {
    defs.push({
      globalIndex: 180 + index,
      tier: 'growth',
      type: 'direct',
      name: null,
      hot: false,
      ownerIndex: 20 + index,
      requestedMemberIndices: [300 + index],
    });
  }
  return defs;
}

function assignMessageCounts(defs) {
  const hot = defs.filter(def => def.hot);
  const groups = defs.filter(def => def.type === 'group' && !def.hot);
  const directs = defs.filter(def => def.type === 'direct');
  assert(hot.length === 1, 'seed requires exactly one hotspot group per tier');
  const hotCounts = splitCounts(5_000, hot.length);
  const groupCounts = splitCounts(4_000, groups.length);
  const directCounts = splitCounts(1_000, directs.length);
  hot[0].messageCount = hotCounts[0];
  groups.forEach((def, index) => {
    def.messageCount = groupCounts[index];
  });
  directs.forEach((def, index) => {
    def.messageCount = directCounts[index];
  });
  assert(
    defs.reduce((total, def) => total + def.messageCount, 0) === 10_000,
    'seed message distribution must total 10,000',
  );
  assert(new Set(defs.map(def => def.globalIndex)).size === defs.length, 'duplicate room index');
}

function attachUsers(defs, users) {
  return defs.map(def => {
    const owner = users[def.ownerIndex];
    assert(owner, `missing owner index ${def.ownerIndex}`);
    const requested = def.requestedMemberIndices.map(index => {
      const user = users[index];
      assert(user, `missing member index ${index}`);
      return user;
    });
    const requestedIds = requested.map(user => user.id);
    assert(!requestedIds.includes(owner.id), `owner ${def.globalIndex} is in its member list`);
    assert(new Set(requestedIds).size === requestedIds.length, `duplicate member in room ${def.globalIndex}`);
    const memberIds = [owner.id, ...requestedIds];
    assert(new Set(memberIds).size === memberIds.length, `duplicate active member in room ${def.globalIndex}`);
    return {
      globalIndex: def.globalIndex,
      tier: def.tier,
      type: def.type,
      name: def.name,
      hot: def.hot,
      ownerId: owner.id,
      senderId: owner.id,
      memberIds,
      memberCount: memberIds.length,
      messageCount: def.messageCount,
      lastSeq: 0,
      messageSamples: [],
    };
  });
}

function readJson(filePath) {
  return JSON.parse(fs.readFileSync(filePath, 'utf8'));
}

const args = parseArgs(process.argv.slice(2));
if (args.help || !args.run || !args.tier) {
  usage();
  process.exit(args.help ? 0 : 2);
}

const runId = args.run;
const tier = args.tier;
const fromBaseline = args.fromBaseline === true;
assert(RUN_ID_RE.test(runId), 'run id must match [A-Za-z0-9][A-Za-z0-9._-]{0,31}');
assert(ATTEMPT_RE.test(S7_ATTEMPT), 'invalid S7_ATTEMPT');
assert(tier === 'baseline' || tier === 'growth', 'tier must be baseline or growth');
assert(tier !== 'growth' || fromBaseline, 'growth requires --from-baseline');
assert(tier !== 'baseline' || !fromBaseline, 'baseline must not use --from-baseline');

const dataTag = dataTagFor(runId);
const baselinePrefix = `s7b${dataTag}`;
const growthPrefix = `s7g${dataTag}`;
const shortRun = runId.slice(0, 20);
const seedDir = path.join(s7EvidenceRoot, 'seed', runId, tier);
const baselineDir = path.join(s7EvidenceRoot, 'seed', runId, 'baseline');
const statePath = path.join(seedDir, 'seed.json');
const summaryPath = path.join(seedDir, 'seed-summary.json');
const configPath = path.join(seedDir, 'seed-config.json');
const dbCheckPath = path.join(seedDir, 'seed-db-check.txt');
const startedAt = new Date();
const startMillis = performance.now();

fs.mkdirSync(seedDir, { recursive: true });
assert(!fs.existsSync(statePath), `seed state already exists at ${statePath}; use a new run id`);

function log(message) {
  console.log(`[s7_seed ${new Date().toISOString()}] ${message}`);
}

const baselineStatePath = path.join(baselineDir, 'seed.json');
let state;
if (tier === 'baseline') {
  state = {
    // Seed state format version 2: every stored entity ID is a decimal
    // Snowflake string; version-1 seed state is not reusable.
    version: 2,
    runId,
    tier,
    dataTag,
    prefixes: [baselinePrefix],
    startedAt: startedAt.toISOString(),
    users: [],
    rooms: [],
    failures: [],
  };
} else {
  assert(fs.existsSync(baselineStatePath), 'growth requires existing baseline seed.json');
  const baselineState = readJson(baselineStatePath);
  assert(baselineState.version === 2, 'unsupported baseline seed version');
  assert(baselineState.runId === runId, 'baseline run id mismatch');
  assert(baselineState.tier === 'baseline', 'baseline state has wrong tier');
  assert(baselineState.dataTag === dataTag, 'baseline data tag mismatch');
  assert(
    baselineState.users.length === 200 &&
      baselineState.rooms.length === 100 &&
      baselineState.rooms.reduce((total, room) => total + room.messageCount, 0) === 10_000,
    'baseline seed is incomplete',
  );
  state = {
    ...baselineState,
    tier,
    prefixes: [baselinePrefix, growthPrefix],
    startedAt: startedAt.toISOString(),
    users: [...baselineState.users],
    rooms: [...baselineState.rooms],
    failures: [],
  };
}

writeJson(configPath, {
  runId,
  tier,
  attempt: S7_ATTEMPT,
  dataTag,
  prefixes: state.prefixes,
  startedAt: startedAt.toISOString(),
  expected: {
    baseline: { users: 200, rooms: 100, messages: 10_000 },
    growth: { users: 400, rooms: 200, messages: 20_000 },
  },
  seedConcurrency,
  credentialsNote: 'S7 test-only fixture credential; never written to seed evidence',
});

// ---- Users ----
const userStart = tier === 'baseline' ? 0 : 200;
const userPrefix = tier === 'baseline' ? baselinePrefix : growthPrefix;
const userIndices = Array.from({ length: 200 }, (_, offset) => userStart + offset);
let registeredCount = 0;
log(`registering ${userIndices.length} real Identity users (${tier})`);
const newUsers = await mapLimit(userIndices, seedConcurrency, async index => {
  const username = `${userPrefix}u${String(index).padStart(4, '0')}`;
  const registered = await registerUser(username);
  registeredCount += 1;
  if (registeredCount % 50 === 0) log(`users registered ${registeredCount}/${userIndices.length}`);
  return { index, tier, id: registered.id, username };
});
state.users.push(...newUsers);
state.users.sort((left, right) => left.index - right.index);
assert(state.users.length === (tier === 'baseline' ? 200 : 400), 'unexpected total user count');
assert(new Set(state.users.map(user => user.id)).size === state.users.length, 'duplicate user id');
assert(new Set(state.users.map(user => user.username)).size === state.users.length, 'duplicate username');
log(`users complete: ${state.users.length} total`);

// ---- Rooms ----
const defs = tier === 'baseline' ? buildBaselineDefs(shortRun) : buildGrowthDefs(shortRun);
assignMessageCounts(defs);
const roomsToCreate = attachUsers(defs, state.users);
for (const room of roomsToCreate) {
  assert(room.type === 'group' || (room.type === 'direct' && room.memberCount === 2), 'bad room plan');
}

const usersById = new Map(state.users.map(user => [user.id, user]));
const tokens = new Map();
const pendingLogins = new Map();
const authStats = { logins: 0, reauthRetries: 0 };

async function acquireToken(user, force = false) {
  if (!force && tokens.has(user.id)) return tokens.get(user.id);
  if (!force && pendingLogins.has(user.id)) return pendingLogins.get(user.id);
  if (force) tokens.delete(user.id);
  const pending = (async () => {
    const loggedIn = await loginUser(user.username);
    assert(loggedIn.id === user.id, `login user id mismatch for ${user.username}`);
    authStats.logins += 1;
    return loggedIn.token;
  })();
  pendingLogins.set(user.id, pending);
  try {
    const token = await pending;
    tokens.set(user.id, token);
    return token;
  } finally {
    pendingLogins.delete(user.id);
  }
}

async function callAs(userId, base, method, pathName, body) {
  const user = usersById.get(userId);
  assert(user, `missing user ${userId}`);
  let token = await acquireToken(user);
  let response = await request(base, method, pathName, token, body);
  if (response.status === 401) {
    authStats.reauthRetries += 1;
    token = await acquireToken(user, true);
    response = await request(base, method, pathName, token, body);
  }
  return response;
}

// G2: every room initial member/direct peer must be a current friend of the creator.
// Establish the required unordered friendships through the real contact write APIs.
const friendshipPairs = new Map();
for (const room of roomsToCreate) {
  const [ownerId, ...requestedMemberIds] = room.memberIds;
  for (const memberId of requestedMemberIds) {
    const ownerIsLow = BigInt(ownerId) < BigInt(memberId);
    const low = ownerIsLow ? ownerId : memberId;
    const high = ownerIsLow ? memberId : ownerId;
    const key = `${low}:${high}`;
    if (!friendshipPairs.has(key)) {
      friendshipPairs.set(key, { requesterId: ownerId, targetId: memberId });
    }
  }
}
assert(friendshipPairs.size > 0, 'seed must establish friendships for room membership');
const friendshipStats = { requested: 0, accepted: 0, autoAccepted: 0, alreadyFriends: 0 };
log(`establishing ${friendshipPairs.size} real friendships (${tier})`);
await mapLimit([...friendshipPairs.values()], seedConcurrency, async pair => {
  const sent = await callAs(pair.requesterId, collaborationBase, 'POST', '/v1/contacts/requests', {
    target_id: pair.targetId,
  });
  if (sent.status !== 200 && sent.status !== 201) {
    throw new Error(
      `friend request failed: ${sent.status} ${sent.json?.error?.code ?? ''}`,
    );
  }
  friendshipStats.requested += 1;
  const outcome = sent.json?.outcome;
  if (outcome === 'already_friends') {
    friendshipStats.alreadyFriends += 1;
    return;
  }
  if (outcome === 'accepted' || sent.json?.request?.status === 'accepted') {
    friendshipStats.autoAccepted += 1;
    return;
  }
  const requestId = sent.json?.request?.id;
  assertSnowflakeId(requestId, 'friend request id');
  const accepted = await callAs(
    pair.targetId,
    collaborationBase,
    'POST',
    `/v1/contacts/requests/${requestId}/accept`,
  );
  if (accepted.status !== 200) {
    throw new Error(
      `friend accept failed: ${accepted.status} ${accepted.json?.error?.code ?? ''}`,
    );
  }
  assert(
    accepted.json?.request?.status === 'accepted',
    `friend accept returned ${accepted.json?.request?.status ?? 'no request'}`,
  );
  friendshipStats.accepted += 1;
});
log(`friendships complete: ${JSON.stringify(friendshipStats)}`);

let roomsCreated = 0;
log(`creating ${roomsToCreate.length} real Collaboration rooms (${tier})`);
const createdRooms = await mapLimit(roomsToCreate, seedConcurrency, async room => {
  const memberIds = room.memberIds.slice(1);
  const body =
    room.type === 'group'
      ? { type: 'group', name: room.name, member_ids: memberIds }
      : { type: 'direct', member_ids: memberIds };
  const response = await callAs(room.ownerId, collaborationBase, 'POST', '/v1/rooms', body);
  if (response.status !== 201) {
    throw new Error(
      `create ${room.type} room ${room.globalIndex} failed: ${response.status} ${response.json?.error?.code ?? ''}`,
    );
  }
  const id = response.json?.id;
  assertSnowflakeId(id, `room ${room.globalIndex}`);
  if (Number.isInteger(response.json?.member_count)) {
    assert(
      response.json.member_count === room.memberCount,
      `room ${room.globalIndex} member count mismatch`,
    );
  }
  roomsCreated += 1;
  if (roomsCreated % 20 === 0) log(`rooms created ${roomsCreated}/${roomsToCreate.length}`);
  return { ...room, id };
});
log(`rooms complete: ${createdRooms.length}`);

// ---- Messages ----
let messagesSent = 0;
const totalNewMessages = createdRooms.reduce((total, room) => total + room.messageCount, 0);
assert(totalNewMessages === 10_000, 'new message total must be 10,000');
log(`sending ${totalNewMessages} real messages (${tier})`);

await mapLimit(createdRooms, seedConcurrency, async room => {
  let lastSeq = 0;
  for (let messageIndex = 0; messageIndex < room.messageCount; messageIndex += 1) {
    const tierCode = room.tier === 'baseline' ? 'b' : 'g';
    const clientMsgId = `s7-${dataTag}-${tierCode}${room.globalIndex}-m${messageIndex}`;
    const content = `S7 seed ${runId} ${room.tier} r${room.globalIndex} m${messageIndex}`;
    const response = await callAs(room.senderId, collaborationBase, 'POST', `/v1/rooms/${room.id}/messages`, {
      client_msg_id: clientMsgId,
      content_type: 'text/plain',
      content,
    });
    if (response.status !== 200) {
      throw new Error(
        `send room ${room.globalIndex} message ${messageIndex} failed: ${response.status} ${response.json?.error?.code ?? ''}`,
      );
    }
    const seq = Number(response.json?.room_seq);
    assert(Number.isSafeInteger(seq) && seq === lastSeq + 1, `room ${room.globalIndex} seq discontinuity`);
    assertSnowflakeId(response.json?.message_id, `room ${room.globalIndex} message`);
    lastSeq = seq;
    if (messageIndex === 0 || messageIndex === room.messageCount - 1) {
      room.messageSamples.push({
        message_id: response.json.message_id,
        room_seq: seq,
        client_msg_id: clientMsgId,
      });
    }
    messagesSent += 1;
    if (messagesSent % 1_000 === 0) {
      log(`messages sent ${messagesSent}/${totalNewMessages}`);
    }
  }
  room.lastSeq = lastSeq;
});
assert(messagesSent === totalNewMessages, 'sent message count mismatch');
state.rooms.push(...createdRooms);
state.rooms.sort((left, right) => left.globalIndex - right.globalIndex);
const totalMessages = state.rooms.reduce((total, room) => total + room.messageCount, 0);
assert(
  state.rooms.length === (tier === 'baseline' ? 100 : 200) &&
    totalMessages === (tier === 'baseline' ? 10_000 : 20_000),
  'seed total room/message mismatch',
);
log(`seed writes complete: users=${state.users.length} rooms=${state.rooms.length} messages=${totalMessages}`);

state.finishedAt = new Date().toISOString();
state.totals = {
  users: state.users.length,
  rooms: state.rooms.length,
  messages: totalMessages,
};
state.operations = {
  newUsersRegistered: newUsers.length,
  newRoomsCreated: createdRooms.length,
  newMessagesSent: messagesSent,
  authLogins: authStats.logins,
  authRetries: authStats.reauthRetries,
  friendshipsRequested: friendshipStats.requested,
  friendshipsAccepted: friendshipStats.accepted,
  friendshipsAutoAccepted: friendshipStats.autoAccepted,
  friendshipsAlreadyFriends: friendshipStats.alreadyFriends,
};
writeJson(statePath, state);

// ---- Read-only authoritative database audit ----
const report = [];
const checks = [];
const outboxByTier = {};

function check(label, expected, actual) {
  const ok = String(expected) === String(actual);
  checks.push({ label, expected, actual, ok });
  if (!ok) log(`CHECK FAILED ${label}: expected ${expected}, actual ${actual}`);
}

function query(label, database, statement) {
  report.push(`--- ${label}\nDB: ${database}\nSQL: ${statement}`);
  const output = runSql(database, statement);
  report.push(output || '(no rows)');
  return output;
}

const tiersToCheck = tier === 'baseline' ? ['baseline'] : ['baseline', 'growth'];
check('state users total', tier === 'baseline' ? 200 : 400, state.users.length);
check(
  'state messages total',
  tier === 'baseline' ? 10_000 : 20_000,
  totalMessages,
);

for (const tierName of tiersToCheck) {
  const tierRooms = state.rooms.filter(room => room.tier === tierName);
  const tierRoomIds = tierRooms.map(room => room.id);
  const roomCount = tierRooms.length;
  const messageCount = tierRooms.reduce((total, room) => total + room.messageCount, 0);
  assert(roomCount > 0 && tierRoomIds.length === roomCount, `missing rooms for ${tierName}`);

  const prefix = tierName === 'baseline' ? baselinePrefix : growthPrefix;
  const userCount = Number(
    query(
      `identity users ${tierName}`,
      'syncwave_identity',
      `SELECT count(*) FROM users WHERE username LIKE ${sqlLiteral(`${prefix}%`)}`,
    ),
  );
  check(`identity users ${tierName}`, 200, userCount);

  // Authoritative friendships: only the real contact write APIs created these pairs.
  const tierFriendshipPairs = new Set();
  for (const room of tierRooms) {
    const [ownerId, ...requestedMemberIds] = room.memberIds;
    for (const memberId of requestedMemberIds) {
      const ownerIsLow = BigInt(ownerId) < BigInt(memberId);
      const low = ownerIsLow ? ownerId : memberId;
      const high = ownerIsLow ? memberId : ownerId;
      tierFriendshipPairs.add(`${low}:${high}`);
    }
  }
  const tierUserIds = state.users.filter(user => user.tier === tierName).map(user => user.id);
  const tierUserList = sqlSnowflakeList(tierUserIds);
  const friendshipRows = Number(
    query(
      `friendships ${tierName}`,
      'syncwave_collaboration',
      tierName === 'baseline'
        ? `SELECT count(*) FROM friendships WHERE user_low IN (${tierUserList}) AND user_high IN (${tierUserList})`
        : `SELECT count(*) FROM friendships WHERE user_low IN (${tierUserList}) OR user_high IN (${tierUserList})`,
    ),
  );
  check(`friendships ${tierName}`, tierFriendshipPairs.size, friendshipRows);

  const roomTypes = Object.fromEntries(
    query(
      `collaboration room types ${tierName}`,
      'syncwave_collaboration',
      `SELECT type, count(*) FROM rooms WHERE id IN (${sqlSnowflakeList(tierRoomIds)}) GROUP BY type ORDER BY type`,
    )
      .split('\n')
      .filter(Boolean)
      .map(line => {
        const [type, count] = line.split('|');
        return [type, Number(count)];
      }),
  );
  const expectedTypes = {
    group: tierRooms.filter(room => room.type === 'group').length,
    direct: tierRooms.filter(room => room.type === 'direct').length,
  };
  check(`rooms group ${tierName}`, expectedTypes.group, roomTypes.group ?? 0);
  check(`rooms direct ${tierName}`, expectedTypes.direct, roomTypes.direct ?? 0);

  const directIds = tierRooms.filter(room => room.type === 'direct').map(room => room.id);
  const pairCount = Number(
    query(
      `direct pairs ${tierName}`,
      'syncwave_collaboration',
      `SELECT count(*) FROM room_pairs WHERE room_id IN (${sqlSnowflakeList(directIds)})`,
    ),
  );
  check(`direct pairs ${tierName}`, expectedTypes.direct, pairCount);

  const activeMembers = Object.fromEntries(
    query(
      `active members ${tierName}`,
      'syncwave_collaboration',
      `SELECT room_id, count(*) FROM room_members WHERE left_at IS NULL AND room_id IN (${sqlSnowflakeList(tierRoomIds)}) GROUP BY room_id ORDER BY room_id`,
    )
      .split('\n')
      .filter(Boolean)
      .map(line => {
        const [roomId, count] = line.split('|');
        return [roomId, Number(count)];
      }),
  );
  for (const room of tierRooms) {
    check(
      `active members ${tierName} room ${room.globalIndex}`,
      room.memberCount,
      activeMembers[room.id] ?? 0,
    );
  }

  const messageRows = Number(
    query(
      `messages count ${tierName}`,
      'syncwave_collaboration',
      `SELECT count(*) FROM messages WHERE room_id IN (${sqlSnowflakeList(tierRoomIds)})`,
    ),
  );
  check(`messages count ${tierName}`, messageCount, messageRows);
  const lastSeqSum = Number(
    query(
      `rooms last_seq sum ${tierName}`,
      'syncwave_collaboration',
      `SELECT coalesce(sum(last_seq), 0) FROM rooms WHERE id IN (${sqlSnowflakeList(tierRoomIds)})`,
    ),
  );
  check(`rooms last_seq sum ${tierName}`, messageCount, lastSeqSum);
  const roomEvents = Number(
    query(
      `room_events count ${tierName}`,
      'syncwave_collaboration',
      `SELECT count(*) FROM room_events WHERE room_id IN (${sqlSnowflakeList(tierRoomIds)})`,
    ),
  );
  check(`room_events count ${tierName}`, messageCount, roomEvents);

  const lastSeqs = Object.fromEntries(
    query(
      `room last_seq ${tierName}`,
      'syncwave_collaboration',
      `SELECT id, last_seq FROM rooms WHERE id IN (${sqlSnowflakeList(tierRoomIds)}) ORDER BY id`,
    )
      .split('\n')
      .filter(Boolean)
      .map(line => {
        const [roomId, lastSeq] = line.split('|');
        return [roomId, Number(lastSeq)];
      }),
  );
  for (const room of tierRooms) {
    check(
      `room last_seq ${tierName} room ${room.globalIndex}`,
      room.lastSeq,
      lastSeqs[room.id] ?? -1,
    );
  }

  const outboxRows = query(
    `outbox ${tierName}`,
    'syncwave_collaboration',
    `SELECT event_type, status, count(*) FROM outbox_events WHERE aggregate_id IN (${sqlSnowflakeList(tierRoomIds)}) GROUP BY event_type, status ORDER BY event_type, status`,
  );
  const outbox = {};
  for (const line of outboxRows.split('\n').filter(Boolean)) {
    const [eventType, status, count] = line.split('|');
    outbox[eventType] ??= {};
    outbox[eventType][status] = Number(count);
  }
  const sumEvents = eventType =>
    Object.values(outbox[eventType] ?? {}).reduce((total, count) => total + count, 0);
  check(`outbox room.created ${tierName}`, roomCount, sumEvents('room.created'));
  check(`outbox message.created ${tierName}`, messageCount, sumEvents('message.created'));
  const unknownEvents = Object.keys(outbox).filter(
    eventType => eventType !== 'room.created' && eventType !== 'message.created',
  );
  check(`outbox unexpected event types ${tierName}`, 0, unknownEvents.length);
  const outboxTotal = Object.values(outbox).reduce(
    (total, statuses) => total + Object.values(statuses).reduce((sum, count) => sum + count, 0),
    0,
  );
  check(`outbox total ${tierName}`, roomCount + messageCount, outboxTotal);
  outboxByTier[tierName] = outbox;
}

const failed = checks.filter(item => !item.ok);
report.push(
  `--- checks\n${checks
    .map(item => `${item.ok ? 'OK' : 'FAIL'} ${item.label}: expected=${item.expected} actual=${item.actual}`)
    .join('\n')}`,
);
fs.writeFileSync(dbCheckPath, `${report.join('\n')}\n`, 'utf8');

const finishedAt = new Date();
const summary = {
  runId,
  tier,
  attempt: S7_ATTEMPT,
  dataTag,
  prefixes: state.prefixes,
  startedAt: state.startedAt,
  finishedAt: finishedAt.toISOString(),
  elapsed_seconds: Number(((performance.now() - startMillis) / 1000).toFixed(3)),
  totals: state.totals,
  newOperations: state.operations,
  checks: {
    ok: failed.length === 0,
    passed: checks.length - failed.length,
    failed: failed.length,
    items: checks,
  },
  outboxByTier,
  dbCheckFile: 'seed-db-check.txt',
  notes: [
    'All users, rooms and messages were created through real Identity/Collaboration HTTP APIs.',
    'SQL was read-only authoritative verification; no SQL was used to create business rows.',
    'Seed state does not contain passwords, access tokens, refresh tokens or tickets.',
  ],
};
writeJson(summaryPath, summary);

if (failed.length > 0) {
  process.exitCode = 1;
  log(`seed verification failed: ${failed.length} checks`);
} else {
  log(`seed verification passed: ${checks.length} checks`);
}
