import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { syncFixtureSql as sql } from './chat-sync-fixture.mjs';

test('real sync token reset after control-log trim rebuilds the directory and keeps room content', { timeout: 120000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `reseta_${suffix}`;
  const userB = `resetb_${suffix}`;
  const password = 'sync reset password 123';
  const baseGroup = `ResetBase ${suffix}`;
  const newGroupA = `ResetNewA ${suffix}`;
  const newGroupB = `ResetNewB ${suffix}`;
  const a = await registerApi(userA, password);
  assert.match(a.user.id, /^[1-9]\d{0,18}$/);
  const b = await registerApi(userB, password);
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const base = await createGroup(loginA.access_token, baseGroup, [b.user.id]);
  await sendApi(loginA.access_token, base.id, 'before reset');
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.getByRole('button', { name: new RegExp(baseGroup) }).click();
  await page.getByRole('log', { name: '消息列表' }).getByText('before reset', { exact: true }).waitFor({ timeout: 20000 });
  await page.waitForTimeout(1000);

  await createGroup(loginA.access_token, newGroupA, [b.user.id]);
  await createGroup(loginA.access_token, newGroupB, [b.user.id]);
  assert.ok(Number(sql(`SELECT count(*) FROM user_control_events WHERE user_id='${a.user.id}'`)) > 0);
  sql(`DELETE FROM user_control_events WHERE user_id='${a.user.id}'`);
  assert.equal(await page.getByRole('button', { name: new RegExp(newGroupA) }).count(), 0);

  await page.getByRole('button', { name: new RegExp(newGroupA) }).waitFor({ timeout: 50000 });
  await page.getByRole('button', { name: new RegExp(newGroupB) }).waitFor({ timeout: 50000 });
  await page.getByRole('log', { name: '消息列表' }).getByText('before reset', { exact: true }).waitFor({ timeout: 20000 });
  assert.equal(await page.getByRole('alert').count(), 0);

  await page.getByRole('button', { name: new RegExp(newGroupA) }).click();
  await page.getByLabel('输入消息').fill('after reset');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await page.getByRole('log', { name: '消息列表' }).getByText('after reset', { exact: true }).waitFor({ timeout: 20000 });
  await page.screenshot({ path: 'test-results/chat-sync-reset.png' });
  assert.deepEqual(errors, []);
});
