import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { statfs } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import WebSocket from 'ws';
import { api, bearer, createGroup, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';

const run = promisify(execFile);
const defaultControl = fileURLToPath(new URL('./chat-native-fault-control.ps1', import.meta.url));
const notificationsControl = fileURLToPath(new URL('./chat-native-notifications.ps1', import.meta.url));
const roles = ['gateway-b', 'seq', 'persist', 'push', 'nats', 'redis', 'postgres'];
const workers = ['seq', 'persist', 'push'];
const endpoints = { identity: 38101, collaboration: 38102, realtime: 38103, realtimeB: 38104, files: 38105 };

async function waitFor(check, label, timeout = 20000) {
  const deadline = Date.now() + timeout;
  do {
    try { const result = await check(); if (result) return result; }
    catch { /* wait for the actual recovering fixture to answer */ }
    await delay(100);
  } while (Date.now() < deadline);
  throw new Error(`Fixture did not reach ${label}`);
}

async function openGateway(token) {
  for (let attempt = 0; attempt < 5; attempt += 1) {
    const response = await fetch(`${services.identity}/v1/auth/ws-ticket`, {
      method: 'POST', headers: bearer(token), signal: AbortSignal.timeout(5000),
    });
    if (response.status === 503) {
      console.log(JSON.stringify({ stage: 'ws-ticket dependency recovering', attempt: attempt + 1 }));
      await delay(200);
      continue;
    }
    assert.equal(response.status, 200, 'Identity supplies a fresh WS ticket');
    const { ticket } = await response.json();
    assert.equal(typeof ticket, 'string', 'Identity returned a real WS ticket');
    const url = new URL('/ws', services.realtimeB);
    url.protocol = 'ws:';
    url.searchParams.set('ticket', ticket);
    const socket = new WebSocket(url, ['syncwave.ws.v5'], { handshakeTimeout: 5000 });
    socket.on('error', () => {});
    const result = await new Promise(resolve => {
      const finish = result => { clearTimeout(timeout); resolve(result); };
      const timeout = setTimeout(() => finish('ready_timeout'), 8000);
      socket.once('close', code => finish(`ws_close_${code}`));
      socket.once('error', error => {
        const status = /^Unexpected server response: (\d{3})$/.exec(error.message)?.[1];
        finish(status ? `upgrade_http_${status}` : 'ws_connection_error');
      });
      socket.once('message', body => {
        try { finish(JSON.parse(body.toString()).type === 'connection.ready' ? 'ready' : 'wrong_first_frame'); }
        catch { finish('invalid_first_frame'); }
      });
    });
    if (result === 'ready') return socket;
    socket.terminate();
    assert.ok(!['wrong_first_frame', 'invalid_first_frame', 'upgrade_http_401', 'upgrade_http_403'].includes(result), result);
    console.log(JSON.stringify({ stage: 'Gateway handshake recovering', outcome: result, attempt: attempt + 1 }));
    await delay(200);
  }
  throw new Error('No real Gateway ready frame after dependency recovery');
}

test('real native process restarts preserve accepted messages and same-key recovery', { timeout: 1800000 }, async t => {
  const fixture = process.env.SYNCWAVE_TEST_NATIVE_FIXTURE;
  assert.ok(fixture && path.isAbsolute(fixture), 'point to the isolated native fixture directory');
  const control = process.env.SYNCWAVE_TEST_NATIVE_FAULT_CONTROL ?? defaultControl;
  assert.ok(path.isAbsolute(control) && path.extname(control) === '.ps1', 'use an absolute fixture controller path');
  for (const [name, port] of Object.entries(endpoints)) assert.equal(services[name], `http://127.0.0.1:${port}`);
  const requested = process.env.SYNCWAVE_TEST_NATIVE_FAULT_ROLE;
  if (requested) assert.ok(roles.includes(requested), 'unknown fixture role');
  const selected = requested ? [requested] : roles;
  const postgresReserve = Number(process.env.SYNCWAVE_TEST_NATIVE_PG_RESERVE_BYTES ?? 0);
  assert.ok(Number.isSafeInteger(postgresReserve) && postgresReserve >= 0, 'invalid PostgreSQL fixture reserve');
  const notOfflinePush = process.env.SYNCWAVE_TEST_NOT_OFFLINE_PUSH === '1';
  const argumentsFor = (role, action) => ['-NoProfile', '-File', control, '-FixtureRoot', fixture, '-Role', role, '-Action', action];
  const command = (role, action) => run('pwsh', argumentsFor(role, action), { timeout: 50000, windowsHide: true });
  const notification = (action, extra = []) => run('pwsh', [
    '-NoProfile', '-File', notificationsControl, '-FixtureRoot', fixture, '-Action', action, ...extra,
  ], { timeout: 50000, windowsHide: true });

  async function notificationReady() {
    try {
      const { stdout } = await notification('worker-ready');
      const ready = JSON.parse(stdout);
      assert.equal(ready.owned, 16);
      return ready;
    } catch (error) {
      if (error.code === 3) return null;
      throw error;
    }
  }

  async function recoverNotifications(deadline = Date.now() + 65000) {
    while (Date.now() < deadline) {
      const ready = await notificationReady();
      if (ready) return ready;
      await notification('worker-start');
      await delay(500);
    }
    throw new Error('Notifications worker did not recover all 16 fixture shard leases');
  }

  async function confirmFanouts(messageIds, deadline) {
    for (const id of messageIds) assert.match(id, /^[1-9][0-9]{0,18}$/);
    while (Date.now() < deadline) {
      const states = await Promise.all(messageIds.map(async id =>
        (await notification('fanout-status', ['-MessageId', id])).stdout.trim()));
      if (states.every(state => state === 'no_target')) return states;
      assert.ok(states.every(state => ['', 'pending', 'no_target'].includes(state)),
        `Unexpected fixture fan-out states: ${states.join(',')}`);
      // Redis can restore the old ownership record before the old process
      // finishes its fail-closed shutdown. Keep watching both ownership and
      // the durable outcomes instead of relying on that first readiness read.
      await recoverNotifications(deadline);
      await delay(250);
    }
    throw new Error('Default notification did not reconcile the persisted test message');
  }
  async function running(role, action = 'status') {
    try { await command(role, action); return true; }
    catch (error) { if (error.code === 3) return false; throw error; }
  }

  async function bringUp(role) {
    const worker = workers.includes(role);
    if (await running(role)) {
      if (!worker) return;
      await waitFor(async () => await running(role, 'worker-ready') || !(await running(role)),
        `${role} ownership or process exit`, 45000);
      if (await running(role, 'worker-ready')) return;
    }
    if (worker) await command(role, 'wait-owner');
    if (role === 'postgres') {
      await command(role, 'up');
    } else {
      execFileSync('pwsh', argumentsFor(role, 'start-detached'), { windowsHide: true, stdio: 'ignore', timeout: 15000 });
    }
    const readiness = worker ? 'worker-ready' : 'status';
    await waitFor(() => running(role, readiness), `${role} ready`);
  }

  const suffix = uniqueSuffix();
  const a = `faulta_${suffix}`;
  const b = `faultb_${suffix}`;
  const password = 'Process fault fixture password 2026+';
  await registerApi(a, password);
  const peer = await registerApi(b, password);
  const sender = await loginApi(a, password);
  const receiver = await loginApi(b, password);
  await makeFriends(sender.access_token, receiver.access_token, peer.user.id);
  const room = await createGroup(sender.access_token, `Fault matrix ${suffix}`, [peer.user.id]);

  async function refresh(login) {
    if (Date.parse(login.access_expires_at) > Date.now() + 90000) return;
    Object.assign(login, await api('identity', '/v1/auth/refresh', { method: 'POST',
      headers: { 'content-type': 'application/json' }, body: JSON.stringify({ refresh_token: login.refresh_token }) }));
  }
  async function submit(key, text) {
    try {
      const response = await fetch(`${services.collaboration}/v1/rooms/${room.id}/messages`, {
        method: 'POST', headers: bearer(sender.access_token), signal: AbortSignal.timeout(5000),
        body: JSON.stringify({ client_msg_id: key, content_type: 'text/plain', content: text,
          ...(notOfflinePush ? { metadata: { not_offline_push: true } } : {}),
        }),
      });
      return { code: response.status, body: await response.json() };
    } catch (error) {
      return { code: 0, failure: error.name };
    }
  }
  const status = key => {
    const params = new URLSearchParams({ room_id: room.id, client_msg_id: key });
    return api('collaboration', `/v1/messages/send-status?${params}`, { headers: bearer(sender.access_token) });
  };
  const down = new Set();
  t.after(async () => {
    for (const role of down) await bringUp(role);
    for (const role of workers) await bringUp(role);
    if (selected.includes('redis')) await recoverNotifications();
  });
  for (const worker of workers) await bringUp(worker);
  if (selected.includes('redis')) await recoverNotifications();
  const pushed = new Map();
  let pushObserver;
  t.after(() => pushObserver?.terminate());
  let previousSequence = 0;
  for (const role of selected) {
    if (role === 'push') {
      await refresh(receiver);
      // Gateway restart cases close every socket on that node. Establish the
      // Push observer after those cases, before injecting the Push-only fault.
      pushObserver = await openGateway(receiver.access_token);
      pushObserver.on('message', raw => {
        const frame = JSON.parse(raw.toString());
        if (frame.type === 'message.created' && frame.data.room_id === room.id) {
          pushed.set(frame.data.client_msg_id, frame.data);
        }
      });
    }
    for (let round = 1; round <= 10; round += 1) {
      await refresh(sender);
      await refresh(receiver);
      const key = randomBytes(16).toString('hex');
      const text = `native process fault ${suffix} ${role} ${round}`;
      if (role === 'postgres' && postgresReserve > 0) {
        const storage = await statfs(path.join(fixture, 'pgdata'));
        const freeBytes = storage.bsize * storage.bavail;
        console.log(JSON.stringify({ role, round, stage: 'storage_preflight', freeBytes, postgresReserve }));
        assert.ok(freeBytes >= postgresReserve, 'not enough available bytes for another isolated PostgreSQL restart');
      }
      const socket = role === 'gateway-b' ? await openGateway(receiver.access_token) : null;
      const start = performance.now();
      console.log(JSON.stringify({ role, round, stage: 'inject', notOfflinePush }));
      assert.ok(await running(role), `${role} must be running before the injected fault`);
      down.add(role);
      let during;
      try {
        await command(role, 'down');
        assert.equal(await running(role), false);
        if (socket) await waitFor(() => socket.readyState === WebSocket.CLOSED, 'actual WS close');
        during = await submit(key, text);
        if (workers.includes(role) || socket) {
          assert.equal(during.code, 200, 'independent stages do not fake unavailability when the input stream is healthy');
          assert.equal(during.body.client_msg_id, key);
          if (role === 'seq' || role === 'persist') assert.notEqual((await status(key)).state, 'persisted');
        } else {
          assert.notEqual(during.code, 200, 'must not announce an accepted send when its write dependencies are offline');
        }
      } finally {
        socket?.terminate();
        await bringUp(role);
        down.delete(role);
      }
      const attempts = {};
      const notifications = role === 'redis' ? { initiallyReady: await recoverNotifications() } : undefined;
      const accepted = await waitFor(async () => {
        const reply = await submit(key, text);
        const outcome = reply.body?.error?.code ?? reply.failure ?? String(reply.code);
        attempts[outcome] = (attempts[outcome] ?? 0) + 1;
        return reply.code === 200 ? reply.body : null;
      // An uncertain broker result leaves the real 30-second send claim intact.
      }, 'same-key queue acceptance', 45000).catch(error => {
        throw new Error(`${error.message} for ${role} round ${round}: ${JSON.stringify(attempts)}`);
      });
      if (during.code === 200) assert.equal(accepted.message_id, during.body.message_id);
      assert.equal(accepted.client_msg_id, key);
      let terminal;
      const recoveryDeadline = Date.now() + (role === 'redis' ? 75000 : 45000);
      do {
        // A Redis disconnect can terminate a worker after the Redis listener
        // has returned. Restart exited fixture workers as a supervisor would.
        if (role === 'redis') {
          await Promise.all(workers.map(worker => bringUp(worker)));
        }
        terminal = await status(key);
        if (terminal.state === 'persisted' || terminal.state === 'failed') break;
        await delay(role === 'redis' ? 1000 : 100);
      } while (Date.now() < recoveryDeadline);
      assert.equal(terminal.state, 'persisted', `${role} round ${round} durable send outcome`);
      assert.equal(terminal.message_id, accepted.message_id);
      assert.equal(terminal.room_seq, previousSequence + 1);
      const visible = await api('collaboration', `/v1/rooms/${room.id}/messages?after_seq=${previousSequence}&limit=10`, {
        headers: bearer(receiver.access_token),
      });
      assert.deepEqual(visible.items.map(item => [item.id, item.client_msg_id, item.content]), [[terminal.message_id, key, text]]);
      if (role === 'gateway-b') (await openGateway(receiver.access_token)).terminate();
      if (role === 'push') {
        assert.equal(pushObserver.readyState, WebSocket.OPEN, 'the real Gateway must retain its observer through a Push restart');
        const received = await waitFor(() => pushed.get(key), 'actual Push delivery after worker restart');
        assert.equal(received.message_id, terminal.message_id);
        assert.equal(received.room_seq, terminal.room_seq);
        assert.equal(received.content, text);
        pushed.delete(key);
      }
      previousSequence = terminal.room_seq;
      let onlineRecoverySequence;
      if (role === 'redis') {
        const observer = await openGateway(receiver.access_token);
        const onlineKey = randomBytes(16).toString('hex');
        const onlineText = `online after redis recovery ${suffix} ${round}`;
        let online;
        observer.on('message', raw => {
          const frame = JSON.parse(raw.toString());
          if (frame.type === 'message.created' && frame.data.room_id === room.id && frame.data.client_msg_id === onlineKey) {
            online = frame.data;
          }
        });
        try {
          const probe = await submit(onlineKey, onlineText);
          assert.equal(probe.code, 200);
          // A worker can still hold its old lease while shutting down after
          // Redis has restarted. Keep the fixture supervisor active until an
          // actual v5 frame proves the recovered path delivered the probe.
          const received = await waitFor(async () => {
            if (!online) await bringUp('push');
            return online;
          }, 'new WebSocket delivery after Redis recovery', Math.max(1, recoveryDeadline - Date.now()));
          assert.equal(received.content, onlineText);
          assert.equal(received.message_id, probe.body.message_id);
          const persisted = await waitFor(async () => {
            const state = await status(onlineKey);
            assert.notEqual(state.state, 'failed');
            return state.state === 'persisted' ? state : null;
          }, 'the online recovery probe to persist');
          assert.equal(persisted.message_id, received.message_id);
          assert.equal(persisted.room_seq, previousSequence + 1);
          assert.equal(received.room_seq, persisted.room_seq);
          if (!notOfflinePush) {
            notifications.fanout = await confirmFanouts([terminal.message_id, persisted.message_id], recoveryDeadline);
          }
          notifications.ready = await recoverNotifications(recoveryDeadline);
          onlineRecoverySequence = persisted.room_seq;
        } finally {
          observer.terminate();
        }
      }
      console.log(JSON.stringify({ role, round, downtimeSendStatus: during.code, attempts,
        newSequence: previousSequence, onlineRecoverySequence, notifications, observedMs: Math.round(performance.now() - start) }));
      if (onlineRecoverySequence !== undefined) previousSequence = onlineRecoverySequence;
    }
    if (role === 'push') {
      pushObserver.terminate();
      pushObserver = undefined;
    }
  }
});
