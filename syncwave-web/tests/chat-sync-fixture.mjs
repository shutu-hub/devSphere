import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { services } from './chat-helpers.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const output = { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], timeout: 10000, windowsHide: true };
const distro = process.env.SYNCWAVE_WSL_DISTRO ?? 'Ubuntu-22.04';
const pgContainer = process.env.SYNCWAVE_SYNC_PG_CONTAINER ?? 'syncwave-s1-20261215-postgres-1';
const pgAdminUser = process.env.SYNCWAVE_SYNC_PG_ADMIN_USER ?? 'syncwave_fixture_admin';

function syncFixtureCommand(statement) {
  const fixture = process.env.SYNCWAVE_TEST_NATIVE_FIXTURE;
  if (fixture) {
    assert.ok(path.isAbsolute(fixture) && path.basename(fixture) === 'fixture');
    assert.equal(services.identity, 'http://127.0.0.1:38101');
    assert.equal(services.collaboration, 'http://127.0.0.1:38102');
    assert.equal(services.realtime, 'http://127.0.0.1:38103');
    const passwords = JSON.parse(readFileSync(path.join(fixture, 'fixture-private.json'), 'utf8'));
    assert.ok(typeof passwords.COLLABORATION_DB_PASSWORD === 'string' && passwords.COLLABORATION_DB_PASSWORD.length > 0);
    const psql = path.join(fixture, '..', 'pg17', 'pgsql', 'bin', 'psql.exe');
    return {
      file: psql,
      args: ['-X', '-At', '-w', '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.1', '-p', '38132',
        '-U', 'syncwave_collaboration_runtime', '-d', 'syncwave_collaboration', '-c', statement],
      env: { ...process.env, PGPASSWORD: passwords.COLLABORATION_DB_PASSWORD },
    };
  }

  const localEnv = readFileSync(path.join(repoRoot, 'syncwave-rust', '.env'), 'utf8');
  const password = localEnv.split(/\r?\n/).find(line => line.startsWith('PG_ADMIN_PASSWORD='));
  assert.ok(password, 'missing local fixture admin password');
  return {
    file: 'wsl',
    args: ['-d', distro, '--exec', 'docker', 'exec',
      '-e', `PGPASSWORD=${password.slice('PG_ADMIN_PASSWORD='.length)}`,
      pgContainer, 'psql', '-X', '-At', '-v', 'ON_ERROR_STOP=1',
      '-U', pgAdminUser, '-d', 'syncwave_collaboration', '-c', statement],
  };
}

export function syncFixtureSql(statement) {
  const { file, args, env } = syncFixtureCommand(statement);
  return execFileSync(file, args, { ...output, env }).trim();
}

export function startSyncFixtureSql(statement) {
  const { file, args, env } = syncFixtureCommand(statement);
  return spawn(file, args, { stdio: output.stdio, windowsHide: output.windowsHide, env });
}
