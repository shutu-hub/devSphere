// G2 Router fail-closed fault injection fixture.
// Runs a real realtime-router binary with a 60s membership cache TTL behind a
// real forwarding HTTP proxy that can be stopped/started as a network-boundary
// fault (no fabricated responses, no collaboration restart). The fixture stops
// only this project's main router and Outbox Worker for the test window and
// restores them in finally.
//
// Scenario:
//  1. real group + real message populate the Router cache (owner + member);
//  2. stop Outbox Worker, remove the member (real member.changed pending), and
//     copy the real baseline message.created Outbox row as a pending replay
//     event; the removal already committed, so the authoritative snapshot will
//     exclude the member;
//  3. stop the collaboration proxy, start the Outbox Worker: the Router's
//     forced refresh on member.changed fails, so it must evict the cached
//     membership; the replay event with the old room_acl_version must also fail
//     closed (no delivery to anyone);
//  4. restart the proxy: the Router retries, fetches the authoritative snapshot
//     (owner only), and may deliver the replay to the owner, but must never
//     deliver it to the removed member.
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
const PROJECT_NETWORK = 'syncwave-s1-20261215_default';
const RUST_IMAGE =
  'rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57';
const NODE_IMAGE = 'node:22-bookworm-slim';
const MAIN_ROUTER = 'syncwave-s1-router-app';
const TEMP_ROUTER = 'syncwave-s1-realtime-router-g2';
const OUTBOX_CONTAINER = 'syncwave-s1-outbox-app';
const PROXY_CONTAINER = 'syncwave-s1-realtime-collab-proxy-g2';
const PROXY_ALIAS = 'syncwave-s1-collab-proxy-g2';
const ENV_FILE_IN_WSL = '/mnt/c/Project/开发项目/devSphere/syncwave-rust/realtime.local.env';
const PROXY_CODE = [
  "const http = require('http');",
  "const upstreamHost = 'syncwave-s1-collaboration-app';",
  'const server = http.createServer((req, res) => {',
  '  const upstream = http.request({',
  "    host: upstreamHost, port: 17002, path: req.url, method: req.method, headers: req.headers,",
  '  }, response => {',
  '    res.writeHead(response.statusCode, response.headers);',
  '    response.pipe(res);',
  '  });',
  "  upstream.on('error', () => res.destroy());",
  '  req.pipe(upstream);',
  '});',
  "server.listen(17002, () => console.log('proxy_ready'));",
].join(' ');

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function envValue(fileName, key) {
  const contents = fs.readFileSync(path.join(repoRoot, 'syncwave-rust', fileName), 'utf8');
  const line = contents.split(/\r?\n/).find(candidate => candidate.startsWith(`${key}=`));
  assert(line, `missing local env key ${key} in ${fileName}`);
  return line.slice(key.length + 1);
}

function docker(...args) {
  return execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', ...args], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

function dockerQuiet(...args) {
  try {
    return docker(...args);
  } catch {
    return '';
  }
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
    signal: AbortSignal.timeout(20_000),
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
    device: { name: 'G2 router fault', platform: 'test' },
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
        }),
      );
    } catch (error) {
      reject(error);
    }
  });
}

async function waitLog(container, pattern, timeoutMs = 15_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const logs = dockerQuiet('logs', container);
    if (logs.includes(pattern)) return;
    await new Promise(done => setTimeout(done, 200));
  }
  throw new Error(`container ${container} did not log ${pattern}`);
}

async function waitRunning(container, timeoutMs = 15_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const value = dockerQuiet(
      'inspect',
      '--format',
      '{{.State.Running}}',
      container,
    ).trim();
    if (value === 'true') return;
    await new Promise(done => setTimeout(done, 200));
  }
  throw new Error(`container ${container} did not start`);
}

let mainRouterStopped = false;
let outboxStopped = false;
let tempRouterStarted = false;
let proxyStarted = false;
let proxyStopped = false;
const ownerWs = { socket: null };
const memberWs = { socket: null };
let results = {};

try {
  // Start test-only infrastructure: stop the main Router so the temporary
  // Router is the sole durable consumer, start a real forwarding proxy and the
  // temporary Router with a long membership cache TTL.
  docker('stop', '-t', '6', MAIN_ROUTER);
  mainRouterStopped = true;

  dockerQuiet('rm', '-f', PROXY_CONTAINER);
  docker(
    'run',
    '-d',
    '--name',
    PROXY_CONTAINER,
    '--network',
    PROJECT_NETWORK,
    '--network-alias',
    PROXY_ALIAS,
    NODE_IMAGE,
    'node',
    '-e',
    PROXY_CODE,
  );
  proxyStarted = true;
  await waitLog(PROXY_CONTAINER, 'proxy_ready');

  dockerQuiet('rm', '-f', TEMP_ROUTER);
  docker(
    'run',
    '-d',
    '--name',
    TEMP_ROUTER,
    '--network',
    PROJECT_NETWORK,
    '--env-file',
    ENV_FILE_IN_WSL,
    '-e',
    `SYNCWAVE_COLLABORATION_INTERNAL_URL=http://${PROXY_ALIAS}:17002`,
    '-e',
    'SYNCWAVE_MEMBERSHIP_CACHE_MS=60000',
    '--mount',
    'type=volume,source=syncwave-s1-target,target=/target',
    RUST_IMAGE,
    '/target/debug/realtime-router',
  );
  tempRouterStarted = true;
  await waitLog(TEMP_ROUTER, 'router_started');

  const owner = await user('rfo');
  const member = await user('rfm');
  await makeFriends(collaborationBase, owner, member);
  const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
    type: 'group',
    name: `G2 router fault ${Date.now()}`,
    member_ids: [member.id],
  });
  assert(created.status === 201, `group create failed ${created.status}`);
  const roomId = created.json.id;
  // Ensure the room.created event has been consumed so the Router cache path is
  // exercised before the baseline message.
  await new Promise(done => setTimeout(done, 500));

  const ownerClient = await openSocket(owner, gatewayA, 'owner@A');
  const memberClient = await openSocket(member, gatewayB, 'member@B');
  ownerWs.socket = ownerClient.socket;
  memberWs.socket = memberClient.socket;
  const readyFrames = await Promise.all([
    ownerClient.waitFor(frame => frame.type === 'connection.ready'),
    memberClient.waitFor(frame => frame.type === 'connection.ready'),
  ]);
  for (const ready of readyFrames) {
    if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
  }

  const baselineMessageCount = (client, messageId) =>
    client.frames.filter(
      frame => frame.type === 'message.created' && frame.data?.message_id === messageId,
    ).length;

  ownerClient.socket.send(
    JSON.stringify({
      type: 'message.send',
      version: 3,
      request_id: 'rf-baseline',
      room_id: roomId,
      client_msg_id: `rf-baseline-${crypto.randomBytes(6).toString('hex')}`,
      content_type: 'text/plain',
      content: 'G2 fail-closed baseline message',
    }),
  );
  const baseline = await ownerClient.waitFor(
    frame => frame.type === 'message.persisted' && frame.request_id === 'rf-baseline',
  );
  const baselineMessageId = baseline.message_id;
  const baselineRoomSeq = baseline.room_seq;
  await ownerClient.waitFor(
    frame => frame.type === 'message.created' && frame.data?.message_id === baselineMessageId,
  );
  await memberClient.waitFor(
    frame => frame.type === 'message.created' && frame.data?.message_id === baselineMessageId,
  );
  const baselineOwnerCount = baselineMessageCount(ownerClient, baselineMessageId);
  const baselineMemberCount = baselineMessageCount(memberClient, baselineMessageId);
  assert(baselineOwnerCount === 1 && baselineMemberCount === 1, 'baseline delivery');

  // Real removal + real replay row, with Outbox Worker temporarily stopped so
  // the replay can be published after the member.changed event.
  docker('stop', '-t', '6', OUTBOX_CONTAINER);
  outboxStopped = true;

  const memberList = await request(
    collaborationBase,
    'GET',
    `/v1/rooms/${roomId}/members?limit=100`,
    owner.token,
  );
  assert(memberList.status === 200, `list members failed ${memberList.status}`);
  const memberRow = memberList.json.items.find(item => item.user_id === member.id);
  assert(memberRow, 'member row missing');
  const removed = await request(
    collaborationBase,
    'DELETE',
    `/v1/rooms/${roomId}/members/${member.id}?expected_epoch=${memberRow.membership_epoch}`,
    owner.token,
  );
  assert(removed.status === 204, `remove member failed ${removed.status}`);
  const changedRowId = sql(
    `SELECT id FROM outbox_events WHERE aggregate_id = '${roomId}' \
       AND event_type = 'room.member.changed' ORDER BY id DESC LIMIT 1`,
  );
  assert(/^[1-9][0-9]{0,18}$/.test(changedRowId), 'member.changed outbox row missing');

  const replayId = (9223372036854775807n - BigInt(crypto.randomInt(1, 1_000_000))).toString();
  const copied = sql(
    `WITH source AS ( \
       SELECT * FROM outbox_events WHERE aggregate_id = '${roomId}' \
         AND event_type = 'message.created' AND aggregate_version = ${baselineRoomSeq} \
       ORDER BY id LIMIT 1 \
     ) \
     INSERT INTO outbox_events \
       (id, event_type, schema_version, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, status, attempts, available_at) \
     SELECT ${replayId}, source.event_type, source.schema_version, source.aggregate_type, \
            source.aggregate_id, source.aggregate_version, source.trace_id, source.payload, \
            'pending', 0, now() \
     FROM source RETURNING id`,
  );
  const copiedId = copied.split(/\r?\n/)[0].trim();
  assert(copiedId === replayId, `replay row insert failed: ${copiedId}`);

  // Network-boundary fault: stop the forwarding proxy and publish both pending
  // events. The Router's snapshot fetches must fail; the cached membership must
  // be evicted.
  docker('stop', '-t', '6', PROXY_CONTAINER);
  proxyStopped = true;
  docker('start', OUTBOX_CONTAINER);
  outboxStopped = false;

  const publishStarted = Date.now();
  let changedPublished = false;
  let replayPublished = false;
  while (Date.now() - publishStarted < 20_000) {
    const statuses = sql(
      `SELECT id || ':' || status FROM outbox_events WHERE id IN ('${changedRowId}', '${replayId}') ORDER BY id`,
    )
      .split(/\r?\n/)
      .filter(Boolean);
    changedPublished = statuses.includes(`${changedRowId}:published`);
    replayPublished = statuses.includes(`${replayId}:published`);
    if (changedPublished && replayPublished) break;
    if (statuses.some(line => line.endsWith(':failed'))) {
      throw new Error(`outbox event failed: ${statuses.join(',')}`);
    }
    await new Promise(done => setTimeout(done, 100));
  }
  assert(changedPublished && replayPublished, 'real Outbox Worker must publish both events');
  await new Promise(done => setTimeout(done, 900));
  assert(
    baselineMessageCount(ownerClient, baselineMessageId) === baselineOwnerCount,
    'owner must not receive the replay while the snapshot dependency is down',
  );
  assert(
    baselineMessageCount(memberClient, baselineMessageId) === baselineMemberCount,
    'removed member must not receive the replay while the snapshot dependency is down',
  );

  // Restore the real forwarding path. The Router retries, fetches the current
  // authoritative membership (owner only) and may deliver the replay to the
  // owner; the removed member must never receive it from the stale cache.
  docker('start', PROXY_CONTAINER);
  proxyStopped = false;
  const recoverStarted = Date.now();
  let ownerRecovered = false;
  while (Date.now() - recoverStarted < 25_000) {
    if (baselineMessageCount(ownerClient, baselineMessageId) > baselineOwnerCount) {
      ownerRecovered = true;
      break;
    }
    await new Promise(done => setTimeout(done, 100));
  }
  await new Promise(done => setTimeout(done, 1_500));
  const finalOwnerCount = baselineMessageCount(ownerClient, baselineMessageId);
  const finalMemberCount = baselineMessageCount(memberClient, baselineMessageId);
  assert(
    finalMemberCount === baselineMemberCount,
    'removed member received the replayed message after snapshot recovery',
  );
  assert(ownerRecovered, 'owner did not receive the retried replay event after dependency recovery');
  assert(ownerClient.closed() === null, 'owner socket must remain connected');
  assert(memberClient.closed() === null, 'removed member socket must remain connected');
  assert(
    ownerClient.frames.every(frame => frame.version === 3) &&
      memberClient.frames.every(frame => frame.version === 3),
    'all routed frames must be protocol v3',
  );

  results = {
    room_id: roomId,
    ws_protocol: 3,
    ws_subprotocol: WS_SUBPROTOCOL,
    baseline_message_id: baselineMessageId,
    outbox: {
      member_changed_row_published: changedPublished,
      replay_row_published: replayPublished,
    },
    during_snapshot_dependency_outage: {
      owner_replay_deliveries: 0,
      removed_member_replay_deliveries: 0,
    },
    after_snapshot_dependency_recovery: {
      owner_replay_deliveries: finalOwnerCount - baselineOwnerCount,
      removed_member_replay_deliveries: finalMemberCount - baselineMemberCount,
      owner_recovered_retry: ownerRecovered,
      removed_member_socket_connected: memberClient.closed() === null,
      membership_cache_ttl_ms: 60000,
    },
    replay_row_id: replayId,
  };
  ownerClient.socket.close(1000, 'G2 router fault complete');
  memberClient.socket.close(1000, 'G2 router fault complete');
  await new Promise(done => setTimeout(done, 200));
} finally {
  if (proxyStopped || proxyStarted) dockerQuiet('start', PROXY_CONTAINER);
  if (proxyStarted) dockerQuiet('rm', '-f', PROXY_CONTAINER);
  if (tempRouterStarted) dockerQuiet('rm', '-f', TEMP_ROUTER);
  if (outboxStopped) dockerQuiet('start', OUTBOX_CONTAINER);
  if (mainRouterStopped) dockerQuiet('start', MAIN_ROUTER);
  if (ownerWs.socket) ownerWs.socket.close(1000, 'G2 router fault cleanup');
  if (memberWs.socket) memberWs.socket.close(1000, 'G2 router fault cleanup');
}

// Main router and outbox must be running again; the test-only containers removed.
assert(docker('inspect', '--format', '{{.State.Running}}', MAIN_ROUTER).trim() === 'true', 'main router not restored');
assert(
  docker('inspect', '--format', '{{.State.Running}}', OUTBOX_CONTAINER).trim() === 'true',
  'outbox worker not restored',
);
console.log(JSON.stringify(results, null, 2));
