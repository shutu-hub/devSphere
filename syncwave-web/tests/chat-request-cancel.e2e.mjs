import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { appEnv, launchApp, registerUi, uniqueSuffix } from './chat-helpers.mjs';
import { startSyncFixtureSql, syncFixtureSql } from './chat-sync-fixture.mjs';

test('cancelled Main chat request returns cancelled while the real sync query is blocked', { timeout: 90000 }, async t => {
  const username = `cancel_${uniqueSuffix()}`;
  assert.match(username, /^[a-z0-9_]+$/);
  const password = 'request cancellation password 123';
  const app = await launchApp(appEnv());
  const lock = { child: null };
  t.after(async () => {
    if (lock.child && lock.child.exitCode === null) lock.child.kill();
    await app.close().catch(() => {});
  });
  const page = await app.firstWindow();
  await registerUi(page, username, password);
  await page.waitForTimeout(1000);
  const lockChild = startSyncFixtureSql(
    `SET application_name = '${username}'; BEGIN; LOCK TABLE user_control_events IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(8); COMMIT;`,
  );
  lock.child = lockChild;
  let locked = false;
  for (let attempt = 0; attempt < 30; attempt += 1) {
    const count = Number(syncFixtureSql(
      "SELECT count(*) FROM pg_locks l JOIN pg_class c ON c.oid = l.relation " +
      "JOIN pg_stat_activity a ON a.pid = l.pid " +
      `WHERE a.application_name = '${username}' AND c.relname = 'user_control_events' AND l.mode = 'AccessExclusiveLock' AND l.granted`,
    ));
    if (count > 0) {
      locked = true;
      break;
    }
    await page.waitForTimeout(200);
  }
  assert.equal(locked, true);
  await page.evaluate(() => {
    window.__cancelProbe = window.syncwave.chat.request({ method: 'GET', path: '/v1/sync', query: { limit: '50' } });
  });
  let waitingOnFixtureLock = false;
  for (let attempt = 0; attempt < 20; attempt += 1) {
    const count = Number(syncFixtureSql(
      "SELECT count(*) FROM pg_stat_activity a WHERE a.wait_event_type = 'Lock' AND EXISTS " +
      "(SELECT 1 FROM pg_stat_activity holder WHERE holder.pid = ANY(pg_blocking_pids(a.pid)) " +
      `AND holder.application_name = '${username}')`,
    ));
    if (count > 0) {
      waitingOnFixtureLock = true;
      break;
    }
    await page.waitForTimeout(150);
  }
  assert.equal(waitingOnFixtureLock, true);
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor({ timeout: 20000 });
  const result = await page.evaluate(() => window.__cancelProbe);
  assert.equal(result.ok, false);
  assert.equal(result.error.code, 'cancelled');
  if (lockChild.exitCode === null) {
    await once(lockChild, 'exit', { signal: AbortSignal.timeout(10000) });
  }
  assert.equal(lockChild.exitCode, 0);
  assert.equal(Number(syncFixtureSql(
    `SELECT count(*) FROM pg_stat_activity WHERE application_name = '${username}'`,
  )), 0);
  console.log(JSON.stringify({ postgresqlLockObserved: true, lockReleased: true, result: result.error.code }));
});
