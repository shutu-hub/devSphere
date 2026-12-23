import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { access, copyFile, mkdir } from 'node:fs/promises';
import {
  appEnv,
  dialogWithHeading,
  launchApp,
  loginApi,
  loginUi,
  makeFriends,
  registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

async function setOpenPath(app, filePath) {
  await app.evaluate((_electron, value) => {
    globalThis.__filesDialog.open.length = 0;
    globalThis.__filesDialog.open.push(value);
  }, filePath);
}

test('real packaged Electron Moments UI with real services: friend feed, publish, like, comment, images, video and cover', { timeout: 360000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'moments ui password 123';
  const userAName = `uimomentsa_${suffix}`;
  const userBName = `uimomentsb_${suffix}`;
  await registerApi(userAName, password, 'Moments Alice', 'syncwave-preview://avatar/sunset');
  const b = await registerApi(userBName, password, 'Moments Bob', 'syncwave-preview://avatar/portrait');
  const loginA = await loginApi(userAName, password);
  const loginB = await loginApi(userBName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const friendTitle = '周末随记 ' + suffix;
  const friendMoment = [
    friendTitle,
    '沿着河岸走了一段，树荫下的风很凉快。',
    '转到桥下时，水面刚好映出对岸亮起来的灯。',
    '本来想赶在天黑前回去，结果多坐了一会儿。',
    '下次准备带一本书来，挑个晴天再走一遍。',
    '回去的路上顺便买了晚饭。',
  ].join('\n');
  const friendMomentResponse = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${loginB.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `friend-${suffix}`,
      content: friendMoment,
      media: [],
      visibility: 'friends',
    }),
  });
  if (!friendMomentResponse.ok) throw new Error(`friend moment create ${friendMomentResponse.status}`);
  await mkdir('test-results', { recursive: true });
  const evidence = path.resolve(process.env.SYNCWAVE_MOMENTS_EVIDENCE ?? 'test-results');
  await mkdir(evidence, { recursive: true });
  const imagePath = path.resolve('assets/icon.png');
  const videoPath = path.resolve('test-results/moments-video-fixture.mp4');
  try {
    await access(videoPath);
  } catch {
    await copyFile(
      path.resolve('../research/repos/mattermost/docs/site/static/images/dm-display.mp4'),
      videoPath,
    );
  }

  const app = await launchApp(appEnv({
    SYNCWAVE_IDENTITY_ENDPOINT: 'http://127.0.0.1:17001',
    SYNCWAVE_COLLABORATION_ENDPOINT: 'http://127.0.0.1:17002',
    SYNCWAVE_REALTIME_ENDPOINT: 'http://127.0.0.1:17003',
    SYNCWAVE_FILES_ENDPOINT: 'http://127.0.0.1:17005',
    SYNCWAVE_SOCIAL_ENDPOINT: 'http://127.0.0.1:17006',
  }));
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await app.evaluate(({ dialog }) => {
    const state = { open: [], save: null };
    globalThis.__filesDialog = state;
    dialog.showOpenDialog = async () => {
      const selected = state.open.shift();
      return selected ? { canceled: false, filePaths: [selected] } : { canceled: true, filePaths: [] };
    };
    dialog.showSaveDialog = async () => ({ canceled: true, filePath: '' });
  });

  await loginUi(page, userAName, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  const friendCard = page.getByRole('article').filter({ hasText: friendTitle });
  await friendCard.waitFor({ timeout: 20000 });
  const expand = friendCard.getByRole('button', { name: '全文', exact: true });
  await expand.click();
  const collapse = friendCard.getByRole('button', { name: '收起', exact: true });
  assert.equal(await collapse.getAttribute('aria-expanded'), 'true');
  await collapse.click();
  assert.equal(await expand.getAttribute('aria-expanded'), 'false');
  const friendAvatar = page.getByRole('button', { name: '查看Moments Bob的朋友圈', exact: true }).locator('img');
  await friendAvatar.waitFor({ timeout: 20000 });
  assert.ok((await friendAvatar.getAttribute('src')).includes('portrait-'));
  assert.ok(await friendAvatar.evaluate(image => image.complete && image.naturalWidth === 192));

  const textMoment = `moments e2e text ${suffix}`;
  await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
  let dialog = dialogWithHeading(page, '发布朋友圈');
  await dialog.getByLabel('文字').fill(textMoment);
  await dialog.getByRole('button', { name: '发布', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  const textCard = page.locator('[data-moment-id]').filter({ hasText: textMoment });
  await textCard.waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(evidence, `feed-text-${suffix}.png`), animations: 'disabled' });

  const actions = textCard.getByRole('button', { name: '更多操作', exact: true });
  await actions.click();
  await page.getByRole('menuitem', { name: '点赞', exact: true }).click();
  await textCard.getByRole('button', { name: /查看点赞列表/ }).waitFor({ timeout: 20000 });
  await actions.click();
  await page.getByRole('menuitem', { name: '取消点赞', exact: true }).waitFor({ timeout: 20000 });
  await page.getByRole('menuitem', { name: /^评论/ }).click();
  await page.getByRole('heading', { name: '动态详情', exact: true }).waitFor({ timeout: 20000 });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '评论内容');
  await page.getByPlaceholder('写评论…').fill(`moments e2e comment ${suffix}`);
  await page.getByRole('button', { name: '发表评论', exact: true }).click();
  await page.getByText(`moments e2e comment ${suffix}`, { exact: true }).waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(evidence, `detail-comment-${suffix}.png`), animations: 'disabled' });
  await page.getByRole('button', { name: '返回朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor();

  const singleMoment = '单图预览 ' + suffix;
  await setOpenPath(app, imagePath);
  await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
  dialog = dialogWithHeading(page, '发布朋友圈');
  await dialog.getByLabel('文字').fill(singleMoment);
  await dialog.getByRole('button', { name: '添加图片', exact: true }).click();
  await dialog.getByText('已上传', { exact: true }).waitFor({ timeout: 30000 });
  await dialog.getByRole('button', { name: '发布', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  const singleImage = page.getByRole('article').filter({ hasText: singleMoment })
    .getByRole('img', { name: '朋友圈图片', exact: true });
  await singleImage.waitFor({ timeout: 30000 });
  const dimensions = await singleImage.evaluate(async image => {
    await image.decode();
    const rect = image.getBoundingClientRect();
    return { height: rect.height, displayed: rect.width / rect.height, natural: image.naturalWidth / image.naturalHeight };
  });
  assert.ok(dimensions.height > 70);
  assert.ok(Math.abs(dimensions.displayed - dimensions.natural) < .02, 'single image preserves its original aspect ratio');

  // Image publish: Main file dialog -> Files upload(moment) -> Social media -> Feed grant/Files read.
  const imageMoment = `moments e2e image ${suffix}`;
  await setOpenPath(app, imagePath);
  await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
  dialog = dialogWithHeading(page, '发布朋友圈');
  await dialog.getByLabel('文字').fill(imageMoment);
  await dialog.getByRole('button', { name: '添加图片', exact: true }).click();
  await dialog.getByText('已上传', { exact: true }).first().waitFor({ timeout: 30000 });
  await setOpenPath(app, imagePath);
  await dialog.getByRole('button', { name: '添加图片', exact: true }).click();
  await dialog.getByText('已上传', { exact: true }).nth(1).waitFor({ timeout: 30000 });
  await dialog.getByRole('button', { name: '发布', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  const imageCard = page.locator('[data-moment-id]').filter({ hasText: imageMoment });
  await imageCard.waitFor({ timeout: 30000 });
  const imageButton = imageCard.getByRole('button', { name: '查看朋友圈图片', exact: true }).first();
  await imageButton.waitFor({ timeout: 30000 });
  const secondImage = imageCard.getByRole('button', { name: '查看朋友圈图片', exact: true }).nth(1);
  await secondImage.waitFor({ timeout: 30000 });
  const imageGrid = await imageButton.boundingBox();
  assert.ok(imageGrid && Math.abs(imageGrid.height - imageGrid.width) <= 1);
  assert.ok(Math.abs((await secondImage.boundingBox()).y - imageGrid.y) <= 1);
  await page.screenshot({ path: path.join(evidence, 'moments-reference.png'), animations: 'disabled' });
  await imageButton.click();
  const viewer = dialogWithHeading(page, '查看媒体');
  await viewer.getByRole('img', { name: '朋友圈图片' }).waitFor({ timeout: 30000 });
  await page.keyboard.press('Escape');
  await viewer.waitFor({ state: 'detached', timeout: 10000 });

  // Own cover: Main file picker -> Files upload(moment_cover) -> Social cover -> grant read.
  await page.getByRole('button', { name: '我的朋友圈', exact: true }).click();
  await page.waitForURL(/\/moments\/users\//, { timeout: 20000 });
  await page.getByRole('region', { name: '用户资料', exact: true }).waitFor({ timeout: 20000 });
  await page.getByRole('button', { name: '更换封面', exact: true }).waitFor({ timeout: 20000 });
  await setOpenPath(app, imagePath);
  await page.getByRole('button', { name: '更换封面', exact: true }).click();
  await page.getByRole('img', { name: '朋友圈封面' }).waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(evidence, `cover-${suffix}.png`), animations: 'disabled' });

  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor();
  const feedCover = page.getByRole('region', { name: '我的朋友圈封面', exact: true });
  const coverImage = feedCover.getByRole('img', { name: '朋友圈封面', exact: true });
  await coverImage.waitFor({ timeout: 30000 });
  assert.ok(await coverImage.evaluate(image => image.complete && image.naturalWidth > 0));
  await feedCover.scrollIntoViewIfNeeded();
  assert.ok(await page.evaluate(() => document.documentElement.scrollHeight <= innerHeight), 'only the feed container scrolls');
  await page.screenshot({ path: path.join(evidence, 'moments-cover-and-feed.png'), animations: 'disabled' });
  await feedCover.evaluate(section => { section.closest('.overflow-y-auto').scrollTop = 320; });
  const feedHeading = page.getByRole('heading', { name: '朋友圈', exact: true });
  await page.waitForFunction(heading => !heading.classList.contains('sr-only'), await feedHeading.elementHandle());
  await page.screenshot({ path: path.join(evidence, 'moments-scrolled-feed.png'), animations: 'disabled' });
  const cardToDelete = page.locator('[data-moment-id]').filter({ hasText: imageMoment });
  await cardToDelete.getByRole('button', { name: '更多操作', exact: true }).click();
  await page.getByRole('menuitem', { name: '删除动态', exact: true }).click();
  const confirmDelete = dialogWithHeading(page, '删除动态');
  await confirmDelete.getByRole('button', { name: '删除动态', exact: true }).click();
  await confirmDelete.waitFor({ state: 'detached', timeout: 30000 });
  await cardToDelete.waitFor({ state: 'detached', timeout: 30000 });

  // Video publish and controlled playback: Files video -> Social media -> Files grant -> Main read.
  const videoMoment = `moments e2e video ${suffix}`;
  await setOpenPath(app, videoPath);
  await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
  dialog = dialogWithHeading(page, '发布朋友圈');
  await dialog.getByLabel('文字').fill(videoMoment);
  await dialog.getByRole('button', { name: '添加视频', exact: true }).click();
  await dialog.getByText('已上传', { exact: true }).waitFor({ timeout: 30000 });
  await dialog.getByRole('button', { name: '发布', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  const videoCard = page.locator('[data-moment-id]').filter({ hasText: videoMoment });
  await videoCard.waitFor({ timeout: 30000 });
  await videoCard.getByRole('button', { name: '播放朋友圈视频', exact: true }).click();
  const videoViewer = dialogWithHeading(page, '查看媒体');
  const video = videoViewer.getByLabel('朋友圈视频', { exact: true });
  await video.waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(evidence, `video-${suffix}.png`), animations: 'disabled' });
  await page.keyboard.press('Escape');
  await videoViewer.waitFor({ state: 'detached', timeout: 10000 });
});
