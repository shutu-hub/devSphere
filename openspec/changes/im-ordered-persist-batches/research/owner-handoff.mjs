import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { requestFixtureJetStream } from '../../../../syncwave-web/tests/chat-native-jetstream.mjs';

const env = process.env;
assert.equal(env.SYNCWAVE_NATS_URL, 'nats://127.0.0.1:39229');
assert.equal(env.PGHOST, '127.0.0.1');
assert.equal(env.PGPORT, '38132');
assert.equal(env.PGDATABASE, 'syncwave_collaboration');
assert.equal(env.SYNCWAVE_MESSAGE_SHARD_START, '16');
assert.equal(env.SYNCWAVE_MESSAGE_SHARD_END, '17');
const psql = env.SYNCWAVE_ORDERED_PSQL;
const redisCli = env.SYNCWAVE_ORDERED_REDIS_CLI;
const workerExe = env.SYNCWAVE_ORDERED_WORKER_BINARY;
assert.ok(psql && redisCli && workerExe);

function command(file, args) {
  const result = spawnSync(file, args, { encoding: 'utf8', windowsHide: true, timeout: 4000 });
  assert.equal(result.status, 0, 'fixture command failed');
  return result.stdout.trim();
}

const sql = query => command(psql, ['-XAtq', '-v', 'ON_ERROR_STOP=1', '-c', query]);
const redis = (...args) => command(redisCli, ['-h', '127.0.0.1', '-p', '38379', '--user', 'collaboration', '--raw', ...args]);
const ownerKey = 'syncwave:message:owner:persist:16';
const release = token => redis('EVAL',
  "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) else return 0 end",
  '1', ownerKey, token);
const stream = 'SYNCWAVE_MESSAGE_TO_PERSIST';
const subject = 'events.message.to_persist.16';
const durable = 'message-persist-16';
async function nats(topic, payload, user = 'setup') {
  const password = user === 'setup' ? env.NATS_SETUP_PASSWORD : env.SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD;
  const response = await requestFixtureJetStream(39229, password, topic, payload, user);
  assert.ok(!response.error, response.error?.description);
  return response;
}
const info = () => nats('$JS.API.CONSUMER.INFO.' + stream + '.' + durable);

async function until(check, description, timeout = 20000) {
  const deadline = Date.now() + timeout;
  do {
    const found = await check();
    if (found) return found;
    await delay(50);
  } while (Date.now() < deadline);
  assert.fail(description);
}

function makeMessage(room, sender, id, content) {
  const length = value => {
    const bytes = Buffer.alloc(8);
    bytes.writeBigUInt64BE(BigInt(value));
    return bytes;
  };
  const field = value => Buffer.concat([length(Buffer.byteLength(value)), Buffer.from(value)]);
  const formatVersion = Buffer.from([0, 0, 0, 1]);
  const hash = createHash('sha256').update(Buffer.concat([
    Buffer.from('syncwave.message.request.v2\0'), field('text/plain'), field(content),
    Buffer.from([0]), length(0), Buffer.from([0]), field(''), field(''), Buffer.from([0]), formatVersion,
  ])).digest('hex');
  const options = Object.fromEntries([
    'is_not_notification', 'is_send_msg', 'is_history', 'is_persistent', 'is_offline_push',
    'is_unread_count', 'is_conversation_update', 'is_sender_sync', 'is_not_private',
    'is_sender_conversation_update', 'is_reaction_from_cache',
  ].map(name => [name, true]));
  const date = new Date().toISOString();
  return {
    schema_version: 2, event_type: 'message.created', event_id: String(BigInt(id) + 65536n),
    trace_id: randomBytes(16).toString('hex'), occurred_at: date,
    data: {
      message_id: id, room_id: room, room_seq: 1, sender_id: sender,
      client_msg_id: randomBytes(16).toString('hex'), request_hash: hash,
      content_type: 'text/plain', content, message_version: 1, created_at: date,
      room_acl_version: 1, sender_membership_epoch: 1, request_fingerprint_version: 2,
      client_flags: { is_online_only: false, not_offline_push: false },
      metadata: { sender_platform: 'unknown', options, at_user_id_list: [], at_all: false,
        attached_info: '', ex: '', offline_push_info: null, client_format_version: 1 },
    },
  };
}

function shardOf(room) {
  let hash = 14695981039346656037n;
  for (const byte of Buffer.from(room)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
  return hash % 18n;
}

const children = [];
const nonce = randomBytes(8).toString('hex');
const oldToken = 'handoff-old-' + nonce;
const newToken = 'handoff-new-' + nonce;
function worker(token, instance) {
  const child = spawn(workerExe, [], { windowsHide: true, env: {
    ...env, SYNCWAVE_MESSAGE_WORKER_ID: token, SYNCWAVE_SNOWFLAKE_INSTANCE_ID: instance,
  }, stdio: ['ignore', 'pipe', 'pipe'] });
  const read = createInterface({ input: child.stdout });
  const record = { child, lost: false, exit: once(child, 'exit') };
  read.on('line', line => { if (line.includes('message_owner_lost')) record.lost = true; });
  child.stderr.on('data', data => { if (String(data).includes('message_owner_lost')) record.lost = true; });
  children.push(record);
  return record;
}

const epoch = Date.UTC(2014, 8, 1);
const base = (BigInt(Math.floor((Date.now() - epoch) / 10)) << 24n) | 6418n;
let room = base;
while (shardOf(String(room)) !== 16n) room += 65536n;
room = String(room);
const sender = String(BigInt(room) + 65536n);
const id = String(BigInt(room) + 131072n);
assert.equal(redis('GET', ownerKey), '', 'isolated shard must have no active owner');
sql("INSERT INTO rooms (id,type,name,created_by) VALUES (" + room + ",'group','Worker owner handoff fixture'," + sender + ')');

let blocker;
try {
  await nats('$JS.API.STREAM.CREATE.' + stream, {
    name: stream, subjects: [subject], retention: 'workqueue', storage: 'file',
    discard: 'new', max_msg_size: 512 * 1024,
  });
  await nats('$JS.API.STREAM.CREATE.SYNCWAVE_MESSAGE_DLQ', {
    name: 'SYNCWAVE_MESSAGE_DLQ', subjects: ['events.message.dlq.persist.16'], retention: 'workqueue', storage: 'file',
  });
  await nats('$JS.API.CONSUMER.CREATE.' + stream + '.' + durable, {stream_name: stream, config: {
    durable_name: durable, filter_subject: subject, ack_policy: 'explicit',
    ack_wait: 10_000_000_000, max_ack_pending: 8, deliver_policy: 'all',
  }});
  blocker = spawn(psql, ['-XAtqw', '-v', 'ON_ERROR_STOP=1'], {
    env: { ...env, PGAPPNAME: 'syncwave-handoff-blocker-' + nonce }, windowsHide: true,
  });
  blocker.stderr.resume();
  const output = createInterface({ input: blocker.stdout });
  let locked = false;
  output.on('line', line => { if (line.trim() === 'lock_held') locked = true; });
  blocker.stdin.write('BEGIN;\nSELECT id FROM rooms WHERE id = ' + room + ' FOR UPDATE;\n\\echo lock_held\n');
  await until(() => locked, 'PostgreSQL room lock was not acquired');
  const blockerPid = sql("SELECT pid FROM pg_stat_activity WHERE application_name='syncwave-handoff-blocker-" + nonce + "'");
  assert.match(blockerPid, /^\d+$/);

  const old = worker(oldToken, '6414');
  await until(() => redis('GET', ownerKey) === oldToken, 'old worker did not acquire its test shard');
  const admitted = await nats(subject, makeMessage(room, sender, id, 'Synthetic owner handoff.'), 'message-seq');
  assert.equal(admitted.stream, stream);
  assert.equal(admitted.seq, 1);
  await until(() => Number(sql('SELECT count(*) FROM pg_stat_activity WHERE ' + blockerPid + ' = ANY(pg_blocking_pids(pid))')) > 0,
    'old worker did not start its real PostgreSQL transaction');

  assert.equal(release(oldToken), '1');
  const successor = worker(newToken, '6415');
  await until(() => redis('GET', ownerKey) === newToken, 'successor did not acquire the test shard', 4000);
  blocker.stdin.end('COMMIT;\n');
  const [oldCode] = await Promise.race([old.exit, delay(4000).then(() => [null])]);
  assert.equal(oldCode, 1, 'old worker must stop after observing the new owner');
  assert.ok(old.lost, 'old Worker reported real owner loss');
  assert.equal(sql('SELECT count(*) FROM messages WHERE id = ' + id), '1', 'old in-flight transaction committed exactly once');
  assert.equal((await info()).ack_floor.stream_seq, 0, 'old worker confirmed the source after losing ownership');
  await until(async () => {
    assert.equal(successor.child.exitCode, null, 'successor exited before confirming');
    const sample = await info();
    return sample.ack_floor.stream_seq === admitted.seq && sample.num_ack_pending === 0;
  }, 'actual successor did not confirm the re-delivered message');
  assert.equal(sql('SELECT count(*) FROM messages WHERE id = ' + id), '1');
  assert.equal(sql("SELECT count(*) FROM outbox_events WHERE aggregate_id=" + id + " AND event_type='notification.message_fanout'"), '1');
  console.log(JSON.stringify({ workers: 2, oldInFlightCommit: true, oldAckFloor: 0,
    successorAckFloor: admitted.seq, persistedRows: 1, notificationSources: 1 }));
} finally {
  if (blocker?.exitCode === null) blocker.kill();
  for (const record of children) {
    if (record.child.exitCode === null) record.child.kill();
    await record.exit.catch(() => {});
  }
  release(oldToken);
  release(newToken);
}
