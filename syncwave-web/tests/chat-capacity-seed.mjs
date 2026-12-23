import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createGroup, loginApi, makeFriends, registerApi, services } from './chat-helpers.mjs';
import { connectPostgresObserver } from './chat-capacity-observer.mjs';

const [tag, cohortArgument, roomArgument, ...extra] = process.argv.slice(2);
const cohorts = Number(cohortArgument);
const rooms = Number(roomArgument);
const password = process.env.SYNCWAVE_CAPACITY_SEED_PASSWORD;
const cohortSize = 6;
assert.ok(/^[0-9a-f]{8,12}$/.test(tag) && Number.isSafeInteger(cohorts) && cohorts > 0
  && Number.isSafeInteger(rooms) && rooms >= cohorts && extra.length === 0,
'usage: node tests/chat-capacity-seed.mjs <hex-tag> <cohorts-of-six> <groups>');
assert.ok(password && password.length >= 16, 'configure the isolated synthetic fixture password');
assert.equal(services.identity, 'http://127.0.0.1:38101');
assert.equal(services.collaboration, 'http://127.0.0.1:38102');
assert.equal(process.env.PGHOST, '127.0.0.1');
assert.equal(process.env.PGPORT, '38132');
assert.equal(process.env.PGDATABASE, 'syncwave_collaboration');

const totals = { accounts: 0, newAccounts: 0, rooms: 0, newRooms: 0, memberships: 0 };
const digest = createHash('sha256');

async function loginSeedAccount(username) {
  try {
    await registerApi(username, password);
    totals.newAccounts += 1;
  } catch (error) {
    if (!error.message.startsWith('identity/v1/auth/register 409 ') || !error.message.includes('"username_taken"')) throw error;
  }
  const account = await loginApi(username, password);
  assert.equal(account.user.username, username, 'isolated credential must resolve to the requested synthetic account');
  assert.match(account.user.id, /^[1-9][0-9]{0,18}$/);
  return account;
}

async function readRooms(postgres, names, memberIds) {
  const rows = await postgres.query(`SELECT r.name, r.id, r.type, r.status,
      COALESCE(string_agg(m.user_id::text, ',' ORDER BY m.user_id::text), '')
    FROM rooms r LEFT JOIN room_members m ON m.room_id = r.id AND m.left_at IS NULL
    WHERE r.name IN (${names.map(name => `'${name}'`).join(',')})
    GROUP BY r.id ORDER BY r.name`);
  const confirmed = new Map();
  for (const [name, id, type, status, members] of rows) {
    assert.ok(!confirmed.has(name), 'synthetic room name must identify exactly one room');
    assert.equal(type, 'group');
    assert.equal(status, 'active');
    assert.equal(members, memberIds, 'synthetic room must have exactly its six active fixture members');
    confirmed.set(name, id);
  }
  return confirmed;
}

const postgres = connectPostgresObserver();
try {
  const [[locked]] = await postgres.query(`SELECT pg_try_advisory_lock(hashtextextended('capacity-seed:${tag}', 0))`);
  assert.equal(locked, 't', 'another seed is already using this fixture tag');
  console.log(JSON.stringify({ tag, planned: { cohorts, rooms, membersPerGroup: cohortSize } }));
  for (let cohort = 0; cohort < cohorts; cohort += 1) {
    const accounts = await Promise.all(Array.from({ length: cohortSize }, (_, index) =>
      loginSeedAccount(`cs${tag}_${cohort}_${index}`)));
    const [owner, ...peers] = accounts;
    const memberIds = accounts.map(account => account.user.id).sort().join(',');
    totals.accounts += accounts.length;
    const names = [];
    for (let room = cohort; room < rooms; room += cohorts) names.push(`Capacity seed ${tag} ${room}`);

    let confirmed = await readRooms(postgres, names, memberIds);
    if (confirmed.size < names.length) {
      for (const peer of peers) await makeFriends(owner.access_token, peer.access_token, peer.user.id);
      for (const name of names.filter(name => !confirmed.has(name))) {
        await createGroup(owner.access_token, name, peers.map(peer => peer.user.id));
        totals.newRooms += 1;
      }
      confirmed = await readRooms(postgres, names, memberIds);
    }
    assert.equal(confirmed.size, names.length);
    totals.rooms += confirmed.size;
    totals.memberships += confirmed.size * cohortSize;
    for (const name of names) digest.update(JSON.stringify([name, confirmed.get(name), memberIds]) + '\n');
    if ((cohort + 1) % 25 === 0) console.log(JSON.stringify({ tag, completedCohorts: cohort + 1, ...totals }));
  }
  console.log(JSON.stringify({ tag, ...totals, fixtureSha256: digest.digest('hex') }));
} catch (error) {
  console.error(error.message.replaceAll(password, '[redacted]'));
  process.exitCode = 1;
} finally {
  postgres.close();
}
