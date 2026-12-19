// Shared real-service helpers for S7 acceptance fixtures. No product mocks,
// fixed success responses or in-memory substitutes are used here.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const repoRoot = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  '../../..',
);
export const S7_ATTEMPT = process.env.S7_ATTEMPT ?? '20261216-s1';
export const s7EvidenceRoot = path.join(
  repoRoot,
  'docs',
  'engineering',
  'evidence',
  'p1',
  'S7',
  S7_ATTEMPT,
);
export const identityBase =
  process.env.SYNCWAVE_S7_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
export const collaborationBase =
  process.env.SYNCWAVE_S7_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
export const gatewayA = process.env.SYNCWAVE_S7_GATEWAY_A ?? 'ws://127.0.0.1:17003';
export const gatewayB = process.env.SYNCWAVE_S7_GATEWAY_B ?? 'ws://127.0.0.1:17004';

// Test-only credential used by S7 fixtures. It is never written to evidence.
export const testPassword =
  process.env.S7_TEST_PASSWORD ?? 'correct horse battery';

const pgContainer = 'syncwave-s1-20261215-postgres-1';
let localEnv;

export function assert(condition, message) {
  if (!condition) throw new Error(message);
}

const SNOWFLAKE_ID_PATTERN = /^[1-9][0-9]{0,18}$/;
const MAX_SNOWFLAKE_ID = 9223372036854775807n;

export function isSnowflakeId(value) {
  return (
    typeof value === 'string' &&
    SNOWFLAKE_ID_PATTERN.test(value) &&
    BigInt(value) <= MAX_SNOWFLAKE_ID
  );
}

export function assertSnowflakeId(value, context = 'id') {
  assert(isSnowflakeId(value), `invalid snowflake id in ${context}: ${value}`);
  return value;
}

function readLocalEnv(key) {
  if (localEnv === undefined) {
    localEnv = fs.readFileSync(path.join(repoRoot, 'syncwave-rust', '.env'), 'utf8');
  }
  const line = localEnv.split(/\r?\n/).find(candidate => candidate.startsWith(`${key}=`));
  assert(line, `missing local env key ${key}`);
  return line.slice(key.length + 1);
}

export async function request(base, method, pathName, token, body, timeoutMs = 120_000) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(timeoutMs),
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

export async function registerUser(username) {
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password: testPassword,
  });
  if (registered.status !== 201) {
    throw new Error(
      `register ${username} failed: ${registered.status} ${registered.json?.error?.code ?? ''}`,
    );
  }
  const id = registered.json?.user?.id;
  assert(isSnowflakeId(id), 'register returned no snowflake user id');
  return { id, username };
}

export async function loginUser(username) {
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password: testPassword,
    device: { name: 'S7 fixture', platform: 'test' },
  });
  if (loggedIn.status !== 200) {
    throw new Error(
      `login ${username} failed: ${loggedIn.status} ${loggedIn.json?.error?.code ?? ''}`,
    );
  }
  const id = loggedIn.json?.user?.id;
  const token = loggedIn.json?.access_token;
  assert(isSnowflakeId(id), 'login returned no snowflake user id');
  assert(typeof token === 'string' && token.length > 0, 'login returned no access token');
  return { id, token };
}

export async function createGroup(token, name, memberIds) {
  const created = await request(collaborationBase, 'POST', '/v1/rooms', token, {
    type: 'group',
    name,
    member_ids: memberIds,
  });
  assert(created.status === 201, `create group failed: ${created.status}`);
  assertSnowflakeId(created.json?.id, 'group id');
  return created.json;
}

export async function createDirect(token, memberId) {
  const created = await request(collaborationBase, 'POST', '/v1/rooms', token, {
    type: 'direct',
    member_ids: [memberId],
  });
  assert(created.status === 201, `create direct failed: ${created.status}`);
  assertSnowflakeId(created.json?.id, 'direct id');
  return created.json;
}

export async function sendMessage(token, roomId, clientMsgId, content) {
  const sent = await request(
    collaborationBase,
    'POST',
    `/v1/rooms/${roomId}/messages`,
    token,
    {
      client_msg_id: clientMsgId,
      content_type: 'text/plain',
      content,
    },
  );
  assert(sent.status === 200, `send message failed: ${sent.status}`);
  assertSnowflakeId(sent.json?.message_id, 'message id');
  return sent.json;
}

export async function mapLimit(items, limit, operation) {
  assert(Number.isInteger(limit) && limit > 0, 'mapLimit requires a positive limit');
  const results = new Array(items.length);
  let next = 0;
  let failure = null;
  async function worker() {
    while (true) {
      if (failure) return;
      const index = next;
      next += 1;
      if (index >= items.length) return;
      try {
        results[index] = await operation(items[index], index);
      } catch (error) {
        failure = error;
        return;
      }
    }
  }
  await Promise.all(
    Array.from({ length: Math.min(limit, Math.max(items.length, 1)) }, () => worker()),
  );
  if (failure) throw failure;
  return results;
}

export function dataTagFor(runId) {
  const slug = runId.toLowerCase().replace(/[^a-z0-9]/g, '').slice(0, 8);
  const hash = crypto.createHash('sha256').update(runId).digest('hex').slice(0, 4);
  return `${slug}${hash}`;
}

export function sqlLiteral(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

export function sqlSnowflakeList(ids) {
  for (const id of ids) assertSnowflakeId(id, 'SQL id list');
  return ids.map(id => sqlLiteral(id)).join(',');
}

export function runSql(database, statement) {
  return execFileSync(
    'wsl',
    [
      '-d',
      'Ubuntu-22.04',
      '--exec',
      'docker',
      'exec',
      '-e',
      `PGPASSWORD=${readLocalEnv('PG_ADMIN_PASSWORD')}`,
      pgContainer,
      'psql',
      '-X',
      '-At',
      '-F',
      '|',
      '-v',
      'ON_ERROR_STOP=1',
      '-U',
      'syncwave_fixture_admin',
      '-d',
      database,
      '-c',
      statement,
    ],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  ).trim();
}

export function writeJson(filePath, value) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, `${JSON.stringify(value, null, 2)}\n`, 'utf8');
}
