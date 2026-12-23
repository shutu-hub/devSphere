import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, rmdir, unlink, writeFile } from 'node:fs/promises';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const port = 39279;
const fields = ['connection_id', 'user_id', 'device_id', 'session_id', 'node_id', 'node_generation', 'platform', 'background'];
const roundsPerBlock = 64;

function validId(value) {
  return typeof value === 'string' && /^[1-9][0-9]{0,18}$/.test(value) && BigInt(value) <= 9223372036854775807n;
}

function expandCompact([connection_id, user_id, device_id, session_id, node_id, node_generation, platform, background]) {
  return { connection_id, user_id, device_id, session_id, node_id, node_generation, platform, background };
}

function encodeCompact(value) {
  assert.ok(Object.keys(value).length === fields.length && fields.every(field => Object.hasOwn(value, field)),
    'unexpected live lease fields');
  const tuple = fields.map(field => value[field]);
  const [connection, user, device, session, node, generation, platform, background] = tuple;
  assert.ok([connection, user, device, session, generation].every(validId), 'invalid live lease IDs');
  assert.ok(typeof node === 'string' && node.length > 0 && typeof platform === 'string' &&
    typeof background === 'boolean', 'invalid live lease metadata');
  const compact = JSON.stringify(tuple);
  const roundTrip = expandCompact(JSON.parse(compact));
  assert.ok(fields.every(field => value[field] === roundTrip[field]), 'compact fixture lease changed identity or metadata');
  return compact;
}

async function connectProbe(secret, child, request, exchange) {
  let socket;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    if (child.exitCode !== null || child.signalCode !== null) throw new Error('isolated Redis exited on startup');
    socket = net.createConnection({ host: '127.0.0.1', port });
    socket.on('error', () => {});
    try {
      await once(socket, 'connect', { signal: AbortSignal.timeout(750) });
      break;
    } catch (error) {
      socket.destroy();
      if (error.code !== 'ECONNREFUSED' || attempt === 39) throw error;
      await delay(125);
    }
  }
  try {
    const auth = await exchange(socket, request(['AUTH', 'lease-probe', secret]), 1);
    assert.equal(auth.values[0], 'OK', 'fixture authentication did not verify ownership of the probe port');
    return socket;
  } catch (error) {
    socket.destroy();
    throw error;
  }
}

async function load(socket, keys, values, request, exchange) {
  for (let offset = 0; offset < keys.length; offset += 48) {
    const group = keys.slice(offset, offset + 48).map((key, index) =>
      request(['SET', key, values[offset + index], 'PX', '120000']));
    const response = await exchange(socket, Buffer.concat(group), group.length);
    assert.ok(response.values.every(value => value === 'OK'), 'isolated Redis did not store all measured values');
  }
}

async function redisStats(socket, request, exchange) {
  const { values: [info] } = await exchange(socket, request(['INFO', 'stats', 'cpu', 'memory', 'clients', 'commandstats']), 1);
  const stats = Object.fromEntries(info.split('\r\n').filter(line => line.includes(':')).map(line => {
    const start = line.indexOf(':');
    return [line.slice(0, start), line.slice(start + 1)];
  }));
  const mget = /(?:^|,)calls=(\d+),usec=(\d+),/.exec(stats.cmdstat_mget ?? '');
  const result = {
    calls: mget ? Number(mget[1]) : 0,
    usec: mget ? Number(mget[2]) : 0,
    cpuSeconds: Number(stats.used_cpu_user) + Number(stats.used_cpu_sys),
    rss: Number(stats.used_memory_rss),
    blockedClients: Number(stats.blocked_clients),
  };
  assert.ok(Object.values(result).every(value => Number.isFinite(value) && value >= 0));
  return result;
}

export async function compareCompactLeases({ executable, indices, leases, live, request, exchange, summary }) {
  assert.equal(path.win32.basename(executable).toLowerCase(), 'redis-server.exe');
  assert.equal(indices.length, 500);
  assert.equal(leases.length, 500);
  const keys = [...indices, ...leases];
  const object = live.raw;
  const compact = [...object.slice(0, 500), ...object.slice(500).map(value => encodeCompact(JSON.parse(value)))];
  const command = Buffer.concat([request(['MGET', ...indices]), request(['MGET', ...leases])]);
  const scratch = await mkdtemp(path.join(tmpdir(), 'syncwave-lease-probe-'));
  const config = path.join(scratch, 'redis.conf');
  const secret = randomBytes(32).toString('hex');
  await writeFile(config, [
    'bind 127.0.0.1', `port ${port}`, 'protected-mode yes', 'save ""', 'appendonly no',
    'user default off', `user lease-probe on >${secret} ~syncwave:realtime:* +mget +set +info +shutdown`,
  ].join('\n'));
  const child = spawn(executable, ['redis.conf'], { cwd: scratch, stdio: 'ignore', windowsHide: true });
  const exited = once(child, 'close').catch(() => []);
  let socket;
  try {
    socket = await connectProbe(secret, child, request, exchange);
    const samples = { object: [], compact: [] };
    const resources = { object: [], compact: [] };
    for (const [name, values] of [['object', object], ['compact', compact], ['compact', compact], ['object', object],
      ['compact', compact], ['object', object], ['object', object], ['compact', compact]]) {
      await load(socket, keys, values, request, exchange);
      await exchange(socket, command, 2);
      const before = await redisStats(socket, request, exchange);
      for (let round = 0; round < roundsPerBlock; round += 1) {
        const response = await exchange(socket, command, 2);
        const decodedAt = performance.now();
        const members = response.values[0].map(value => JSON.parse(value));
        const records = response.values[1].map(value => {
          const decoded = JSON.parse(value);
          return name === 'compact' ? expandCompact(decoded) : decoded;
        });
        const decodeMs = performance.now() - decodedAt;
        assert.equal(members.length, indices.length);
        assert.equal(records.length, leases.length);
        assert.ok(response.values.flat().every((value, index) => value === values[index]), 'Redis fixture returned different values');
        samples[name].push({ milliseconds: response.milliseconds, decodeMs, txBytes: response.txBytes, rxBytes: response.rxBytes });
      }
      const after = await redisStats(socket, request, exchange);
      assert.equal(after.calls - before.calls, roundsPerBlock * 2);
      resources[name].push({ ...after, usec: after.usec - before.usec, calls: after.calls - before.calls,
        cpuSeconds: after.cpuSeconds - before.cpuSeconds });
    }
    return Object.fromEntries(Object.entries(samples).map(([name, rows]) => [name, {
      count: rows.length,
      ...Object.fromEntries(['milliseconds', 'decodeMs', 'txBytes', 'rxBytes'].map(field => [field, summary(rows, field)])),
      redisMgetMicrosecondsPerCommand: resources[name].reduce((sum, row) => sum + row.usec, 0) /
        resources[name].reduce((sum, row) => sum + row.calls, 0),
      redisCpuSeconds: resources[name].reduce((sum, row) => sum + row.cpuSeconds, 0),
      redisRssMax: Math.max(...resources[name].map(row => row.rss)),
      redisBlockedClientsMax: Math.max(...resources[name].map(row => row.blockedClients)),
    }]));
  } finally {
    if (socket) {
      await exchange(socket, request(['SHUTDOWN', 'NOSAVE']), 1).catch(() => {});
      socket.destroy();
    }
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await exited;
    await unlink(config);
    await rmdir(scratch);
  }
}
