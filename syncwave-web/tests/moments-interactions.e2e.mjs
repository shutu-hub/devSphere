import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { mkdir } from 'node:fs/promises';
import {
  appEnv,
  dialogWithHeading,
  launchApp,
  loginApi,
  loginUi,
  registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

test('Moments detail supports root comments, replies and reply deletion in the real UI', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `momentscomments_${suffix}`;
  const password = 'moments comments password 123';
  await registerApi(username, password, 'Moments Comments');
  const login = await loginApi(username, password);
  const content = `moments interactions ${suffix}`;
  const created = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${login.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `interactions-${suffix}`,
      content,
      media: [],
      visibility: 'friends',
    }),
  });
  assert.equal(created.status, 201);
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-interactions');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  const card = page.locator('[data-moment-id]').filter({ hasText: content });
  await card.waitFor({ timeout: 30000 });
  await card.getByRole('button', { name: '更多操作', exact: true }).click();
  await page.getByRole('menuitem', { name: /^评论/ }).click();
  await page.getByRole('heading', { name: '动态详情', exact: true }).waitFor({ timeout: 20000 });

  const rootText = `root comment ${suffix}`;
  const replyText = `reply comment ${suffix}`;
  await page.getByPlaceholder('写评论…').fill(rootText);
  await page.getByRole('button', { name: '发表评论', exact: true }).click();
  const commentList = page.getByRole('list', { name: '评论列表', exact: true });
  await commentList.getByText(rootText, { exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: '回复这条评论', exact: true }).click();
  await page.getByPlaceholder('写下回复…').fill(replyText);
  await page.getByRole('button', { name: '回复', exact: true }).click();
  await commentList.getByText(replyText, { exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: /^查看全部 \d+ 条回复$/ }).click();
  await page.getByRole('button', { name: '收起回复', exact: true }).waitFor({ timeout: 20000 });
  await page.screenshot({ path: path.join(evidence, `reply-${suffix}.png`), animations: 'disabled' });

  const reply = commentList.getByText(replyText, { exact: true }).first();
  await reply.locator('..').getByRole('button', { name: '删除评论', exact: true }).click();
  const confirm = dialogWithHeading(page, '删除评论');
  await confirm.getByRole('button', { name: '删除评论', exact: true }).click();
  await confirm.waitFor({ state: 'detached', timeout: 30000 });
  await commentList.getByText(replyText, { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  await commentList.getByText(rootText, { exact: true }).waitFor({ timeout: 20000 });
  await commentList.getByText(rootText, { exact: true }).locator('..')
    .getByRole('button', { name: '删除评论', exact: true }).click();
  const rootConfirm = dialogWithHeading(page, '删除评论');
  await rootConfirm.getByRole('button', { name: '删除评论', exact: true }).click();
  await rootConfirm.waitFor({ state: 'detached', timeout: 30000 });
  await commentList.getByText(rootText, { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
});
