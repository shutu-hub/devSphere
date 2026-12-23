import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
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
import { contrast } from './contrast.mjs';

const endpoint = {
  SYNCWAVE_IDENTITY_ENDPOINT: 'http://127.0.0.1:17001',
  SYNCWAVE_COLLABORATION_ENDPOINT: 'http://127.0.0.1:17002',
  SYNCWAVE_REALTIME_ENDPOINT: 'http://127.0.0.1:17003',
  SYNCWAVE_FILES_ENDPOINT: 'http://127.0.0.1:17005',
  SYNCWAVE_SOCIAL_ENDPOINT: 'http://127.0.0.1:17006',
};

async function resize(app, page, width, height) {
  if (width < 960) {
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0].setMinimumSize(390, 640);
    });
  }
  await app.evaluate(({ BrowserWindow }, size) => {
    BrowserWindow.getAllWindows()[0].setSize(...size);
  }, [width, height]);
  await page.waitForFunction(w => window.innerWidth === w, width);
  await page.waitForTimeout(250);
}

async function assertNoOverflow(page, label) {
  const overflow = await page.evaluate(() =>
    Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) > window.innerWidth);
  assert.equal(overflow, false, `${label}: no horizontal overflow`);
}

async function assertTargets(page, label) {
  const small = await page.evaluate(() => Array.from(document.querySelectorAll('button, [role="button"]'))
    .map(element => {
      const rect = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return {
        label: element.getAttribute('aria-label') || element.textContent?.trim().slice(0, 30) || '',
        width: rect.width,
        height: rect.height,
        visible: rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden' && style.display !== 'none' &&
          element.getClientRects().length > 0,
      };
    })
    .filter(item => item.visible && (item.width < 44 || item.height < 44)));
  assert.deepEqual(small, [], `${label}: interactive targets must be >=44px`);
}

async function settledContrast(page, label) {
  await page.waitForTimeout(350);
  await contrast(page, label);
}

function docker(action, container) {
  execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', action, container], {
    stdio: 'ignore',
  });
}

async function waitForSocialReady() {
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      const response = await fetch('http://127.0.0.1:17006/health/ready');
      if (response.ok) return;
    } catch { /* startup window */ }
    await new Promise(resolve => setTimeout(resolve, 500));
  }
  throw new Error('social service did not become ready');
}

test('Moments accessibility: empty/composer states, four widths, contrast, targets, focus, reduced motion', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `a11ymoments_${suffix}`;
  const password = 'moments a11y password 123';
  await registerApi(username, password, 'Moments A11y');
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-a11y');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv(endpoint));
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText('还没有朋友圈', { exact: true }).waitFor({ timeout: 20000 });

  for (const [width, height] of [[1280, 800], [960, 640], [760, 640], [390, 640]]) {
    await resize(app, page, width, height);
    await assertNoOverflow(page, `moments-empty-${width}`);
    await page.screenshot({ path: path.join(evidence, `empty-${width}-${suffix}.png`), animations: 'disabled' });
    if (width === 1280 || width === 390) {
      await settledContrast(page, `moments-empty-${width}`);
      await assertTargets(page, `moments-empty-${width}`);
    }
  }

  await resize(app, page, 1280, 800);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const transition = await page.getByRole('button', { name: '发布朋友圈', exact: true })
    .evaluate(element => getComputedStyle(element).transitionDuration);
  assert.equal(transition, '0s');
  await page.emulateMedia({ reducedMotion: 'no-preference' });

  await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
  const composer = dialogWithHeading(page, '发布朋友圈');
  await composer.waitFor();
  assert.equal(await composer.getByRole('button', { name: '发布', exact: true }).isDisabled(), true);
  await composer.getByLabel('文字').fill('朋友圈无障碍草稿');
  assert.equal(await composer.getByRole('button', { name: '发布', exact: true }).isDisabled(), false);
  await settledContrast(page, 'moments-composer-1280');
  await assertTargets(page, 'moments-composer-1280');
  await page.screenshot({ path: path.join(evidence, `composer-1280-${suffix}.png`), animations: 'disabled' });
  await page.keyboard.press('Tab');
  assert.equal(await page.evaluate(() => document.querySelector('[role="dialog"]').contains(document.activeElement)), true);
  await composer.getByRole('button', { name: '取消', exact: true }).click();
  const discard = dialogWithHeading(page, '放弃发布');
  await discard.waitFor({ timeout: 10000 });
  await discard.getByRole('button', { name: '放弃', exact: true }).click();
  await composer.waitFor({ state: 'detached', timeout: 10000 });
});

test('Moments denies a non-friend profile with a real permission state and returns to feed', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'moments denied password 123';
  const aName = `a11ydenieda_${suffix}`;
  const bName = `a11ydeniedb_${suffix}`;
  await registerApi(aName, password, 'Denied Alice');
  const b = await registerApi(bName, password, 'Denied Bob');
  const loginB = await loginApi(bName, password);
  const created = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${loginB.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `denied-${suffix}`,
      content: `nonfriend secret ${suffix}`,
      media: [],
      visibility: 'friends',
    }),
  });
  assert.equal(created.status, 201);
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-a11y');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv(endpoint));
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, aName, password);
  await page.evaluate(userId => {
    window.location.hash = `#/moments/users/${userId}`;
  }, b.user.id);
  await page.getByText('无法查看该用户的朋友圈', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await page.getByText(`nonfriend secret ${suffix}`, { exact: true }).count(), 0);
  await page.screenshot({ path: path.join(evidence, `permission-denied-${suffix}.png`), animations: 'disabled' });
  await page.getByRole('button', { name: '返回朋友圈', exact: true })
    .filter({ hasText: '返回朋友圈' }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
});

test('Moments keeps the real loading state while Social is slow, then resolves', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `momentload_${suffix}`;
  const password = 'moments loading password 123';
  await registerApi(username, password, 'Moments Loading');
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-a11y');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv(endpoint));
  let paused = false;
  t.after(async () => {
    try {
      if (paused) docker('unpause', 'social-it-social');
      await app.close().catch(() => {});
    } catch { /* final service state is checked by evidence scripts */ }
  });
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  docker('pause', 'social-it-social');
  paused = true;
  try {
    await page.getByRole('button', { name: '朋友圈', exact: true }).click();
    await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
    await page.getByText('正在加载朋友圈…', { exact: true }).waitFor({ timeout: 10000 });
    await page.screenshot({ path: path.join(evidence, `loading-${suffix}.png`), animations: 'disabled' });
    docker('unpause', 'social-it-social');
    paused = false;
    await page.getByText('还没有朋友圈', { exact: true }).waitFor({ timeout: 30000 });
  } finally {
    if (paused) docker('unpause', 'social-it-social');
  }
});

test('Moments dependency failure shows a real error and retries after Social recovers', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `momenterr_${suffix}`;
  const password = 'moments failure password 123';
  await registerApi(username, password, 'Moments Failure');
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-a11y');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv(endpoint));
  let socialStopped = false;
  t.after(async () => {
    try {
      if (socialStopped) docker('start', 'social-it-social');
      await app.close().catch(() => {});
    } catch { /* final service state is checked by evidence scripts */ }
  });
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  docker('stop', 'social-it-social');
  socialStopped = true;
  try {
    await page.getByRole('button', { name: '朋友圈', exact: true }).click();
    await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
    const alert = page.getByRole('alert').filter({ hasText: '朋友圈加载失败' });
    await alert.waitFor({ timeout: 30000 });
    await page.screenshot({ path: path.join(evidence, `error-${suffix}.png`), animations: 'disabled' });
    docker('start', 'social-it-social');
    socialStopped = false;
    await waitForSocialReady();
    await alert.getByRole('button', { name: '重试', exact: true }).click();
    await page.getByText('还没有朋友圈', { exact: true }).waitFor({ timeout: 30000 });
    await page.screenshot({ path: path.join(evidence, `recovered-${suffix}.png`), animations: 'disabled' });
  } finally {
    if (socialStopped) docker('start', 'social-it-social');
  }
});
