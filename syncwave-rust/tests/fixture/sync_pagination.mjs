// S5 real pagination checks: fixed control H, stable room_id directory,
// history baseline and after_change scan-position paging.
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
    device: { name: 'S5 pagination', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function createRoom(owner, member) {
  const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
    type: 'group',
    name: `S5 page ${Date.now()}-${crypto.randomBytes(3).toString('hex')}`,
    member_ids: [member.id],
  });
  assert(created.status === 201, `create room failed ${created.status} ${created.text}`);
  return created.json.id;
}

async function sync(user, token, limit = 2) {
  const query = new URLSearchParams({ limit: String(limit) });
  if (token) query.set('since', token);
  const result = await request(gatewayBase, 'GET', `/v1/sync?${query}`, user.token);
  assert(result.status === 200, `sync failed ${result.status} ${result.text}`);
  return result.json;
}

function pageHasMore(page) {
  return ['control', 'rooms', 'contacts', 'friend_requests', 'blocks'].some(
    segment => page?.[segment]?.has_more === true,
  );
}

async function collectRound(owner, firstToken, firstPage, beforeComplete) {
  const page = firstPage;
  const controlItems = [...page.control.items];
  const rooms = [...page.rooms.items];
  let token = page.token;
  let current = page;
  let completion = null;
  let calls = 0;
  while (pageHasMore(current)) {
    calls += 1;
    assert(calls < 20, 'sync round did not terminate');
    current = await sync(owner, token, 2);
    controlItems.push(...current.control.items);
    rooms.push(...current.rooms.items);
    token = current.token;
    if (beforeComplete && calls === 1) {
      completion = await beforeComplete();
    }
  }
  return { controlItems, rooms, token, completion };
}

const owner = await user('pgo');
const member = await user('pgm');
await makeFriends(collaborationBase, owner, member);
const initialRooms = [];
for (let index = 0; index < 5; index += 1) {
  initialRooms.push(await createRoom(owner, member));
}

const firstPage = await sync(owner, undefined, 2);
assert(firstPage.control.items.length === 2, 'first control page should be full');
assert(firstPage.control.has_more, 'first control page should have more');
assert(firstPage.rooms.items.length === 2, 'first directory page should be full');
assert(firstPage.rooms.has_more, 'first directory page should have more');

let addedRoom = null;
const round = await collectRound(owner, firstPage.token, firstPage, async () => {
  addedRoom = await createRoom(owner, member);
  return addedRoom;
});
assert(addedRoom, 'late room was not created');
assert(round.controlItems.length === 5, `control round should contain exactly H=5, got ${round.controlItems.length}`);
assert(
  !round.controlItems.some(item => item.room_id === addedRoom),
  'control event created after H must wait for the next round',
);
for (const roomId of initialRooms) {
  assert(
    round.rooms.some(room => room.id === roomId),
    'directory must enumerate every visible room in the round',
  );
}
if (round.rooms.some(room => room.id === addedRoom)) {
  console.log('late_room_seen_in_directory_current_round=true');
}

const nextRound = await collectRound(owner, round.token, await sync(owner, round.token, 2));
assert(
  nextRound.controlItems.some(item => item.room_id === addedRoom),
  'late room control event must appear in the next round',
);
assert(nextRound.rooms.some(room => room.id === addedRoom), 'next directory must include late room');

const afterChangeRoom = await createRoom(owner, member);
const history = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${afterChangeRoom}/messages?limit=1`,
  owner.token,
);
assert(history.status === 200 && typeof history.json.change_token === 'string', 'history baseline missing');
const baseline = history.json.change_token;

const messageIds = [];
for (let index = 0; index < 5; index += 1) {
  const sent = await request(
    collaborationBase,
    'POST',
    `/v1/rooms/${afterChangeRoom}/messages`,
    owner.token,
    {
      client_msg_id: `page-${index}-${crypto.randomBytes(4).toString('hex')}`,
      content_type: 'text/plain',
      content: `pagination message ${index}`,
    },
  );
  assert(sent.status === 200, `send ${index} failed ${sent.status}`);
  messageIds.push(sent.json.message_id);
}

let after = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${afterChangeRoom}/messages?after_change=${encodeURIComponent(baseline)}&limit=2`,
  owner.token,
);
assert(after.status === 200, `after_change first page failed ${after.status}`);
assert(after.json.items.length === 2 && after.json.has_more, 'after_change first page should have two and more');
const afterItems = [...after.json.items];
let afterToken = after.json.next;
const lateMessage = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${afterChangeRoom}/messages`,
  owner.token,
  {
    client_msg_id: `late-${crypto.randomBytes(4).toString('hex')}`,
    content_type: 'text/plain',
    content: 'late after_change message',
  },
);
assert(lateMessage.status === 200, `late send failed ${lateMessage.status}`);
for (let calls = 0; calls < 20; calls += 1) {
  const last = [...afterItems].at(-1)?.room_seq ?? 0;
  const nextPage = await request(
    collaborationBase,
    'GET',
    `/v1/rooms/${afterChangeRoom}/messages?after_change=${encodeURIComponent(afterToken)}&limit=2`,
    owner.token,
  );
  assert(nextPage.status === 200, `after_change continuation failed ${nextPage.status} ${nextPage.text}`);
  afterItems.push(...nextPage.json.items);
  afterToken = nextPage.json.next;
  if (!nextPage.json.has_more) break;
  assert(last > 0, 'after_change page ordering');
}
assert(afterItems.length === 5, `after_change current round should return 5 changes, got ${afterItems.length}`);
assert(
  !afterItems.some(item => item.id === lateMessage.json.message_id),
  'after_change event after fixed U must wait for the next round',
);

const afterNext = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${afterChangeRoom}/messages?after_change=${encodeURIComponent(afterToken)}&limit=2`,
  owner.token,
);
assert(afterNext.status === 200, `after_change next round failed ${afterNext.status}`);
assert(
  afterNext.json.items.some(item => item.id === lateMessage.json.message_id),
  'after_change next round must include the late message',
);

console.log(
  JSON.stringify(
    {
      initial_room_count: initialRooms.length,
      control_round_items: round.controlItems.length,
      late_room_in_current_control: round.controlItems.some(item => item.room_id === addedRoom),
      late_room_in_next_control: nextRound.controlItems.some(item => item.room_id === addedRoom),
      after_change_round_items: afterItems.length,
      late_message_in_current_after_change: afterItems.some(item => item.id === lateMessage.json.message_id),
      late_message_in_next_after_change: afterNext.json.items.some(item => item.id === lateMessage.json.message_id),
    },
    null,
    2,
  ),
);
