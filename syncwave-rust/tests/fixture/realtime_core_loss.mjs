// S4 Core NATS loss boundary: a real Gateway node is SIGKILLed while its Redis
// lease remains. Router still publishes the member's node target and ACKs its
// route attempt; the owner on another Gateway receives both following messages.
// S4 intentionally does not recover the killed node's client (that is S5 sync).
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayA = 'ws://127.0.0.1:17003';
const gatewayLoss = process.env.SYNCWAVE_REALTIME_GATEWAY_LOSS ?? 'ws://127.0.0.1:17005';
const lossContainer =
  process.env.SYNCWAVE_REALTIME_GATEWAY_LOSS_CONTAINER ?? 'syncwave-s1-realtime-loss';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function docker(...args) {
  return execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', ...args], {
    encoding: 'utf8',
  });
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
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

async function user(prefix, login) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) throw new Error(`register failed: ${registered.status}`);
  if (!login) return { id: registered.json.user.id };
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S4 core loss', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function issueTicket(account) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  if (issued.status !== 200) throw new Error(`ticket failed: ${issued.status}`);
  return issued.json.ticket;
}

function connect(base, ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${base}/ws?ticket=${encodeURIComponent(ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    let closed = null;
    let protocolError = null;
    ws.addEventListener('open', () => {
      if (ws.protocol !== WS_SUBPROTOCOL) {
        protocolError = `negotiated subprotocol ${ws.protocol}`;
      }
    });
    ws.addEventListener('message', event => frames.push(JSON.parse(event.data)));
    ws.addEventListener('close', event => {
      closed = { code: event.code, reason: event.reason };
    });
    ws.addEventListener('open', () => resolve({ ws, frames, closed: () => closed, protocolError: () => protocolError }));
    ws.addEventListener('error', () => reject(new Error('WebSocket error')));
  });
}

async function waitFor(client, predicate, timeoutMs = 20_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const found = client.frames.find(predicate);
    if (found) return found;
    if (client.protocolError()) throw new Error(client.protocolError());
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error('frame timeout');
}

async function authenticate(account) {
  const ticket = await issueTicket(account);
  const client = await connect(gatewayA, ticket);
  const ready = await waitFor(client, frame => frame.type === 'connection.ready');
  if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
  return client;
}

// The temp Gateway is started by the caller before this script; B connects there.
const owner = await user('clo', true);
const member = await user('clm', true);
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S4 core loss ${Date.now()}`,
  member_ids: [member.id],
});
if (created.status !== 201) throw new Error(`create room failed: ${created.status}`);
const roomId = created.json.id;

const ownerClient = await authenticate(owner);
const memberTicket = await issueTicket(member);
const memberClient = await connect(gatewayLoss, memberTicket);
const memberReady = await waitFor(memberClient, frame => frame.type === 'connection.ready');
if (memberReady.version !== 3) throw new Error(`member ready version ${memberReady.version}`);

docker('kill', lossContainer);
await new Promise(resolve => setTimeout(resolve, 200));
const memberClose = memberClient.closed();
for (let index = 1; index <= 2; index += 1) {
  const requestId = `core-loss-${index}`;
  const clientMsgId = `core-loss-${index}-${crypto.randomBytes(4).toString('hex')}`;
  ownerClient.ws.send(
    JSON.stringify({
      type: 'message.send',
      version: 3,
      request_id: requestId,
      room_id: roomId,
      client_msg_id: clientMsgId,
      content_type: 'text/plain',
      content: `after killed node ${index}`,
    }),
  );
  await waitFor(
    ownerClient,
    frame => frame.type === 'message.persisted' && frame.request_id === requestId,
  );
  await waitFor(
    ownerClient,
    frame => frame.type === 'message.created' && frame.data?.content === `after killed node ${index}`,
  );
}
const ownerCreated = ownerClient.frames.filter(frame => frame.type === 'message.created');
if (!ownerClient.frames.every(frame => frame.version === 3)) {
  throw new Error('owner client received a non-v3 frame');
}
console.log(
  JSON.stringify(
    {
      room_id: roomId,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      killed_node_container: lossContainer,
      member_connection_closed: memberClose,
      owner_received_message_created: ownerCreated.length,
      member_received_after_kill: memberClient.frames.filter(
        frame => frame.type === 'message.created',
      ).length,
      s4_recovery: 'not implemented; S5 /v1/sync is required',
    },
    null,
    2,
  ),
);
ownerClient.ws.close(1000, 'core loss probe complete');
await new Promise(resolve => setTimeout(resolve, 200));
