// Development smoke for the OpenIM-style message pipeline. It talks to the
// running staged/final Collaboration server over HTTP, the mapped Redis port,
// and the internal read-only /v1/sync projection. No secrets are printed.
//
// Usage:
//   node tests/fixture/openim_pipeline_smoke.mjs \
//     --room 650914419609452544 --sender 650914413536092160 \
//     --base-url http://127.0.0.1:18002

import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const rustRoot = path.join(repoRoot, 'syncwave-rust');

function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    if (!key.startsWith('--')) throw new Error(`unexpected argument: ${key}`);
    args[key.slice(2)] = argv[i + 1];
    i += 1;
  }
  return args;
}

function readEnvFile(filePath) {
  const values = {};
  for (const line of fs.readFileSync(filePath, 'utf8').split(/\r?\n/)) {
    if (line.startsWith('#') || !line.includes('=')) continue;
    const separator = line.indexOf('=');
    values[line.slice(0, separator)] = line.slice(separator + 1);
  }
  return values;
}

const args = parseArgs(process.argv.slice(2));
const roomId = args.room;
const senderId = args.sender;
const baseUrl = (args['base-url'] ?? 'http://127.0.0.1:18002').replace(/\/$/, '');
if (!roomId || !senderId) {
  throw new Error('usage: --room <id> --sender <id> [--base-url <url>]');
}
const composeEnv = readEnvFile(path.join(rustRoot, '.env'));
const localEnv = readEnvFile(path.join(rustRoot, 'collaboration.local.env'));
const serviceToken = localEnv.SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN;
const redisPassword = composeEnv.REDIS_COLLABORATION_PASSWORD;
const redisPort = Number(composeEnv.SYNCWAVE_REDIS_PORT ?? 16379);
if (!serviceToken || !redisPassword) throw new Error('missing local service/Redis credential');

class RedisReplyError extends Error {}

function encodeRedis(args_) {
  const parts = [`*${args_.length}\r\n`];
  for (const arg of args_) {
    const text = String(arg);
    parts.push(`$${Buffer.byteLength(text, 'utf8')}\r\n${text}\r\n`);
  }
  return parts.join('');
}

class RespParser {
  constructor() {
    this.buffer = Buffer.alloc(0);
  }

  push(chunk) {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    const parsed = this.tryParseValue(0);
    if (!parsed) return null;
    this.buffer = this.buffer.subarray(parsed.next);
    return parsed.value;
  }

  tryParseValue(offset) {
    if (offset >= this.buffer.length) return null;
    const type = this.buffer[offset];
    const lineEnd = this.buffer.indexOf('\r\n', offset + 1);
    if (lineEnd < 0) return null;
    const line = this.buffer.toString('utf8', offset + 1, lineEnd);
    if (type === 43) return { value: line, next: lineEnd + 2 }; // simple string
    if (type === 45) return { value: new RedisReplyError(line), next: lineEnd + 2 };
    if (type === 58) return { value: Number(line), next: lineEnd + 2 }; // integer
    if (type === 36) {
      const length = Number(line);
      if (length === -1) return { value: null, next: lineEnd + 2 };
      const start = lineEnd + 2;
      const end = start + length;
      if (this.buffer.length < end + 2) return null;
      return { value: this.buffer.toString('utf8', start, end), next: end + 2 };
    }
    if (type === 42) {
      const count = Number(line);
      if (count === -1) return { value: null, next: lineEnd + 2 };
      let next = lineEnd + 2;
      const values = [];
      for (let i = 0; i < count; i += 1) {
        const parsed = this.tryParseValue(next);
        if (!parsed) return null;
        values.push(parsed.value);
        next = parsed.next;
      }
      return { value: values, next };
    }
    throw new Error(`unsupported RESP type ${type}`);
  }
}

class RedisClient {
  constructor(port, username, password) {
    this.port = port;
    this.username = username;
    this.password = password;
    this.parser = new RespParser();
    this.pending = null;
    this.queue = Promise.resolve();
  }

  async connect() {
    this.socket = net.createConnection({ host: '127.0.0.1', port: this.port });
    await new Promise((resolve, reject) => {
      this.socket.once('connect', resolve);
      this.socket.once('error', reject);
    });
    this.socket.on('data', chunk => {
      try {
        const value = this.parser.push(chunk);
        if (value === null || this.pending === null) return;
        const pending = this.pending;
        this.pending = null;
        if (value instanceof RedisReplyError) pending.reject(value);
        else pending.resolve(value);
      } catch (error) {
        if (this.pending) {
          const pending = this.pending;
          this.pending = null;
          pending.reject(error);
        }
      }
    });
    this.socket.on('error', error => {
      if (this.pending) {
        const pending = this.pending;
        this.pending = null;
        pending.reject(error);
      }
    });
    await this.command('AUTH', this.username, this.password);
  }

  command(...args_) {
    const request = () => new Promise((resolve, reject) => {
      this.pending = { resolve, reject };
      this.socket.write(encodeRedis(args_));
    });
    this.queue = this.queue.then(request, request);
    return this.queue;
  }

  close() {
    this.socket?.destroy();
  }
}

function internalHeaders(userId) {
  return {
    Authorization: `Bearer ${serviceToken}`,
    'x-syncwave-user-id': String(userId),
    'x-syncwave-device-id': '1001',
    'x-syncwave-session-id': '1002',
  };
}

async function fetchJson(url, options = {}) {
  const response = await fetch(url, {
    ...options,
    signal: AbortSignal.timeout(options.timeoutMs ?? 15000),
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

async function syncRoom(userId, room) {
  const response = await fetchJson(
    `${baseUrl}/internal/v1/sync?limit=100`,
    { headers: internalHeaders(userId) },
  );
  if (response.status !== 200) {
    throw new Error(`sync returned ${response.status}: ${response.text.slice(0, 200)}`);
  }
  return response.json.rooms.items.find(item => item.id === room) ?? null;
}

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const redis = new RedisClient(redisPort, 'collaboration', redisPassword);
await redis.connect();

try {
  const initialRoom = await syncRoom(senderId, roomId);
  if (!initialRoom) throw new Error('room is not visible through internal sync');
  const targetSeq = initialRoom.last_seq;
  const seqKey = `syncwave:message:room:${roomId}:seq`;
  let currentSeq = await redis.command('GET', seqKey);
  let seeded = false;
  if (currentSeq === null) {
    const result = await redis.command('SET', seqKey, String(targetSeq), 'NX');
    seeded = result !== null;
    currentSeq = await redis.command('GET', seqKey);
  }
  if (Number(currentSeq) !== targetSeq) {
    throw new Error(
      `sequence precondition failed: redis=${currentSeq} postgres=${targetSeq}`,
    );
  }

  const clientMsgId = `openim-smoke-${Date.now()}`;
  const content = `pipeline smoke ${Date.now()}`;
  const sendBody = {
    user_id: String(senderId),
    client_msg_id: clientMsgId,
    content_type: 'text/plain',
    content,
  };
  const sendUrl = `${baseUrl}/internal/v1/rooms/${roomId}/messages`;
  const requestHeaders = {
    Authorization: `Bearer ${serviceToken}`,
    'content-type': 'application/json',
  };
  const accepted = await fetchJson(sendUrl, {
    method: 'POST',
    headers: requestHeaders,
    body: JSON.stringify(sendBody),
  });
  if (accepted.status !== 200) {
    throw new Error(`accept returned ${accepted.status}: ${accepted.text.slice(0, 300)}`);
  }
  const ack = accepted.json;
  const ackKeys = Object.keys(ack).sort().join(',');
  if (ackKeys !== 'client_msg_id,created_at,message_id,room_id') {
    throw new Error(`unexpected accepted ACK fields: ${ackKeys}`);
  }
  if (ack.room_id !== roomId || ack.client_msg_id !== clientMsgId) {
    throw new Error('accepted ACK identity mismatch');
  }

  const idemKey = `syncwave:message:idem:${roomId}:${senderId}:${clientMsgId}`;
  const prepareKey = `syncwave:message:prepare:${ack.message_id}`;
  const idKey = `syncwave:message:id:${ack.message_id}`;
  const expectedSeq = targetSeq + 1;
  const cacheKey = `syncwave:message:room:${roomId}:msg:${expectedSeq}`;
  const deadline = Date.now() + 30_000;
  let persisted = false;
  let idemTtl = -1;
  let syncLastSeq = targetSeq;
  while (Date.now() < deadline) {
    idemTtl = await redis.command('PTTL', idemKey);
    const room = await syncRoom(senderId, roomId);
    syncLastSeq = room?.last_seq ?? -1;
    if (
      idemTtl > 0 &&
      idemTtl <= 360_000 &&
      syncLastSeq === expectedSeq &&
      room?.last_message?.id === ack.message_id
    ) {
      persisted = true;
      break;
    }
    await sleep(125);
  }
  if (!persisted) {
    throw new Error(
      `message did not persist within deadline: idem_pttl=${idemTtl} sync_last_seq=${syncLastSeq}`,
    );
  }
  const persistedRoom = await syncRoom(senderId, roomId);
  const redisAfter = {
    prepareExists: await redis.command('EXISTS', prepareKey),
    cacheExists: await redis.command('EXISTS', cacheKey),
    idIndexExists: await redis.command('EXISTS', idKey),
  };
  const idemRaw = await redis.command('GET', idemKey);
  const idem = idemRaw ? JSON.parse(idemRaw) : null;

  const replay = await fetchJson(sendUrl, {
    method: 'POST',
    headers: requestHeaders,
    body: JSON.stringify(sendBody),
  });
  const conflict = await fetchJson(sendUrl, {
    method: 'POST',
    headers: requestHeaders,
    body: JSON.stringify({ ...sendBody, content: `${content} changed` }),
  });
  const afterReplayRoom = await syncRoom(senderId, roomId);

  const report = {
    room_id: roomId,
    sender_id: senderId,
    server: baseUrl,
    seeded_sequence_key: seeded,
    target_seq_before: targetSeq,
    accepted: ack,
    persisted: true,
    sync_last_seq: persistedRoom.last_seq,
    sync_last_message_matches_id: persistedRoom.last_message?.id === ack.message_id,
    sync_last_message_matches_sender: persistedRoom.last_message?.sender_id === senderId,
    sync_last_message_matches_client_msg_id:
      persistedRoom.last_message?.client_msg_id === clientMsgId,
    redis_after_cleanup: redisAfter,
    idempotency: {
      pttl_ms: idemTtl,
      state: idem?.state ?? null,
      message_matches: idem?.message_id === ack.message_id,
    },
    duplicate_send: {
      status: replay.status,
      same_message_id: replay.json?.message_id === ack.message_id,
      same_created_at: replay.json?.created_at === ack.created_at,
      has_room_seq: Object.hasOwn(replay.json ?? {}, 'room_seq'),
    },
    conflicting_send: {
      status: conflict.status,
      code: conflict.json?.error?.code ?? null,
    },
    replay_did_not_advance_seq: afterReplayRoom?.last_seq === expectedSeq,
  };
  console.log(JSON.stringify(report, null, 2));
  if (redisAfter.prepareExists || redisAfter.cacheExists || redisAfter.idIndexExists) {
    process.exitCode = 2;
  }
  if (replay.status !== 200 || !report.duplicate_send.same_message_id) process.exitCode = 3;
  if (conflict.status !== 409 || report.conflicting_send.code !== 'message_conflict') {
    process.exitCode = 4;
  }
  if (!report.replay_did_not_advance_seq) process.exitCode = 5;
} finally {
  redis.close();
}
