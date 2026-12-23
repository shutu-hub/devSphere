import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import {
  api, appEnv, bearer, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';

const width = 1534;
const height = 975;
const announcement = '周六 9 点，东门集合';

async function bounds(locator) {
  const rect = await locator.boundingBox();
  assert.ok(rect, 'expected a visible layout box');
  return rect;
}

function near(actual, target, tolerance, label) {
  assert.ok(Math.abs(actual - target) <= tolerance, label + ': ' + actual + ' vs ' + target);
}

test('packaged desktop reference geometry, group information and contact search', { timeout: 180_000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'reference parity check 123';
  const people = [];
  const names = ['我', '小岚', '阿泽', '苏苏'];
  const avatarKeys = [null, 'portrait', 'sunset', 'penguin'];
  for (const [index, name] of names.entries()) {
    const username = 'reference' + index + '_' + suffix;
    const avatar = avatarKeys[index] && 'syncwave-preview://avatar/' + avatarKeys[index];
    const registration = await registerApi(username, password, name, avatar);
    const session = await loginApi(username, password);
    const profile = await api('identity', '/v1/users/' + registration.user.id, { headers: bearer(session.access_token) });
    assert.equal(profile.avatar_url, avatar);
    people.push({ username, id: registration.user.id, token: session.access_token, avatar: avatarKeys[index] });
  }

  const [owner, lan, ze, susu] = people;
  for (const friend of people.slice(1)) await makeFriends(owner.token, friend.token, friend.id);
  const group = await createGroup(owner.token, '周末小队', [lan.id, ze.id, susu.id]);
  const service = 'http://127.0.0.1:17002';
  const groupPath = service + '/v1/rooms/' + group.id;
  const headers = { authorization: 'Bearer ' + owner.token, 'content-type': 'application/json' };
  const detail = await fetch(groupPath, { headers });
  assert.ok(detail.ok, 'load current group profile');
  const profile = await detail.json();
  const patched = await fetch(groupPath, {
    method: 'PATCH', headers,
    body: JSON.stringify({ expected_profile_version: profile.profile_version, announcement }),
  });
  assert.ok(patched.ok, 'save reference announcement');
  for (const [name, text] of [
    ['生活分享', '周末去哪里玩？'], ['运营小组', '活动方案已更新'], ['技术交流群', '好的，收到'],
  ]) {
    const room = await createGroup(owner.token, name, [lan.id]);
    await sendApi(lan.token, room.id, text);
  }
  for (const [person, text] of [
    [lan, '周六九点出发？'], [ze, '我在东门等你们。'], [owner, '好，东门见。'], [lan, '记得带水。'],
  ]) await sendApi(person.token, group.id, text);
  const otherRoom = await createGroup(owner.token, '产品讨论组', [lan.id]);
  await sendApi(lan.token, otherRoom.id, '下周的需求评审安排');

  const out = path.resolve(process.env.SYNCWAVE_REFERENCE_EVIDENCE ?? 'test-results');
  await mkdir(out, { recursive: true });
  const app = await launchApp(appEnv());
  t.after(() => app.close());
  const page = await app.firstWindow();
  await app.evaluate(({ BrowserWindow }, size) => BrowserWindow.getAllWindows()[0].setContentSize(...size), [width, height]);
  await page.waitForFunction(size => innerWidth === size[0] && innerHeight === size[1], [width, height]);
  assert.equal(await page.evaluate(() => devicePixelRatio), 1, '100% Windows display scale');
  await loginUi(page, owner.username, password);
  await writeFile(path.join(out, 'reference-users.json'), JSON.stringify(people.map(({ username, id, avatar }) => ({ username, id, avatar })), null, 2));
  await page.getByRole('button', { name: '通讯录', exact: true }).click();
  await page.getByRole('heading', { name: '联系人' }).waitFor();
  const search = page.getByRole('searchbox', { name: '搜索联系人' });
  const list = page.getByRole('list', { name: '好友列表' });
  const lanRow = list.locator('[data-contact-id="' + lan.id + '"]');
  const zeRow = list.locator('[data-contact-id="' + ze.id + '"]');
  for (const person of people.slice(1)) {
    const image = list.locator('[data-contact-id="' + person.id + '"] img');
    await image.waitFor({ timeout: 20000 });
    assert.ok((await image.getAttribute('src')).includes(person.avatar + '-'), 'correct local image for ' + person.username);
    assert.ok(await image.evaluate(node => node.complete && node.naturalWidth === 192), 'avatar pixels loaded');
  }
  await page.screenshot({ path: path.join(out, 'contacts-reference.png'), animations: 'disabled' });
  await search.fill('小岚');
  await lanRow.waitFor();
  await zeRow.waitFor({ state: 'detached' });
  await search.fill('无匹配资料');
  await page.getByText('没有匹配的联系人', { exact: true }).waitFor();
  await page.getByRole('button', { name: '消息', exact: true }).click();
  await page.locator('[data-room-id="' + group.id + '"]').click({ timeout: 30000 });
  const sidebar = page.getByRole('complementary', { name: '群信息侧栏' });
  await sidebar.getByText(announcement, { exact: true }).waitFor();
  for (const person of people.slice(1)) {
    await sidebar.locator('[data-sidebar-member-id="' + person.id + '"] img').waitFor();
  }
  await page.screenshot({ path: path.join(out, 'group-avatar-reference.png'), animations: 'disabled' });
  const messages = page.getByRole('log', { name: '消息列表' });
  await messages.getByText('记得带水。', { exact: true }).waitFor();
  const input = page.getByRole('textbox', { name: '输入消息' });
  await input.fill('我带两瓶');
  await input.blur();
  await page.evaluate(() => document.fonts.ready);
  const rail = await bounds(page.getByRole('navigation', { name: '主导航' }));
  const directory = await bounds(page.getByRole('complementary', { name: '消息' }));
  const right = await bounds(sidebar);
  const chat = page.getByRole('region', { name: '与群聊的会话' });
  const header = await bounds(chat.locator('header'));
  const composer = await bounds(input);
  const measurement = { rail, directory, right, header, composer };
  await writeFile(path.join(out, 'reference-bounds.json'), JSON.stringify(measurement, null, 2));
  await page.screenshot({ path: path.join(out, 'chat-reference-open.png'), animations: 'disabled' });
  near(directory.x, 113, 2, 'rail boundary');
  near(header.x, 458, 2, 'directory boundary');
  near(right.x, 1145, 2, 'group information boundary');
  near(header.y + header.height, 145, 2, 'chat header separator');
  near(composer.y, 903, 4, 'composer top');
  near(composer.x, 593, 4, 'composer left');
  await contrast(page, 'desktop-reference-chat');

  await sidebar.getByRole('button', { name: '关闭群信息' }).click();
  await sidebar.waitFor({ state: 'detached' });
  const opener = chat.getByRole('button', { name: '群信息', exact: true });
  assert.ok(await opener.evaluate(button => document.activeElement === button));
  assert.equal(await input.inputValue(), '我带两瓶');
  await page.screenshot({ path: path.join(out, 'chat-reference-closed.png'), animations: 'disabled' });
  await opener.click();
  await sidebar.waitFor();

});
