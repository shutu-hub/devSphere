import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import path from 'node:path';

test('desktop security settings and narrow bridge are registered, not empty scaffolding', async () => {
  const main = await readFile(new URL('../electron/main.ts', import.meta.url), 'utf8');
  const preload = await readFile(new URL('../electron/preload.ts', import.meta.url), 'utf8');
  for (const flag of ['nodeIntegration: false', 'contextIsolation: true', 'sandbox: true', 'webSecurity: true', "action: 'deny'", 'setPermissionRequestHandler', 'frame !== event.sender.mainFrame', 'frame.url.split']) assert.ok(main.includes(flag), flag);
  for (const name of ['getAppInfo', 'checkHealth', 'auth', 'chat', 'minimize', 'toggleMaximize', 'close']) assert.ok(preload.includes(name));
  for (const name of ['login', 'logout', 'me', 'register']) assert.ok(preload.includes(name));
  for (const name of ['onExpired', 'request', 'realtime', 'connect', 'onState', 'onFrame']) assert.ok(preload.includes(name));
  assert.ok(preload.includes('presenceSubscriptions'));
  for (const name of ['files', 'pickUpload', 'retryUpload', 'cancelUpload', 'readMetadata', 'readImage', 'saveFile', 'cancelOperation', 'onUpload']) assert.ok(preload.includes(name));
  for (const name of ['status', 'configure', 'list', 'create', 'history', 'remove', 'submit', 'stop', 'openReference']) {
    assert.ok(preload.includes(`ipcRenderer.invoke('agent:${name}'`));
  }
  assert.ok(preload.includes("subscribe('agent:run'"));
  assert.equal(preload.includes('send:'), false);
  for (const endpoint of ['/v1/auth/register', '/v1/auth/login', '/v1/auth/refresh', '/v1/auth/logout', '/v1/users/me']) assert.ok(main.includes(endpoint), endpoint);
  for (const handler of ["ipcMain.handle('chat:request'", "ipcMain.handle('chat:realtime:connect'", "ipcMain.handle('chat:realtime:disconnect'", "ipcMain.handle('chat:realtime:presenceSubscriptions'", 'auth:expired']) assert.ok(main.includes(handler), handler);
  assert.equal(preload.includes('access_token'), false);
  assert.equal(preload.includes('refresh_token'), false);
  assert.equal(main.includes('localStorage'), false);
  for (const forbidden of ['unsafe-eval', 'unsafe-inline', 'shell.open', 'nodeIntegration: true']) assert.equal(main.includes(forbidden), false);
  const html = await readFile(new URL('../index.html', import.meta.url), 'utf8');
  assert.ok(html.includes("script-src 'self'"));
  const app = await readFile(new URL('../src/main.tsx', import.meta.url), 'utf8');
  assert.ok(app.includes('HashRouter')); assert.ok(app.includes('retry: false'));
});
test('actual official shadcn components use Radix, not replacement controls', async () => {
  const button = await readFile(new URL('../src/shared/ui/button.tsx', import.meta.url), 'utf8');
  const dialog = await readFile(new URL('../src/shared/ui/dialog.tsx', import.meta.url), 'utf8');
  const app = await readFile(new URL('../src/app/desktop-shell.tsx', import.meta.url), 'utf8');
  const chatFiles = [
    'chat-workspace.tsx', 'chat-panel.tsx', 'message-list.tsx', 'new-room-dialog.tsx', 'connection-status.tsx', 'chat-parts.tsx',
  ];
  const contactFiles = [
    'contacts-workspace.tsx', 'new-friends-panel.tsx', 'add-friend-panel.tsx', 'blocks-panel.tsx',
    'contact-profile.tsx', 'add-friend-action.tsx', 'add-friend-dialog.tsx', 'direct-info-sheet.tsx',
    'friend-picker.tsx', 'profile-card.tsx',
  ];
  const surfaces = await Promise.all([
    ...chatFiles.map(file => readFile(new URL(`../src/features/chat/${file}`, import.meta.url), 'utf8')),
    ...contactFiles.map(file => readFile(new URL(`../src/features/contacts/${file}`, import.meta.url), 'utf8')),
    readFile(new URL('../src/features/groups/group-info-sheet.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/shared/components/confirm-dialog.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/shared/components/user-avatar.tsx', import.meta.url), 'utf8'),
  ]);
  const surface = [app, ...surfaces].join('\n');
  const filesSurfaces = await Promise.all([
    'attachment-composer.tsx', 'file-message.tsx', 'file-save-button.tsx', 'room-avatar.tsx',
  ].map(file => readFile(new URL(`../src/features/files/${file}`, import.meta.url), 'utf8')));
  const filesSurface = [
    ...filesSurfaces,
    await readFile(new URL('../src/features/groups/group-avatar-section.tsx', import.meta.url), 'utf8'),
  ].join('\n');
  const stickerSurface = (await Promise.all([
    'sticker-picker.tsx', 'sticker-favorite-action.tsx',
  ].map(file => readFile(new URL(`../src/features/stickers/${file}`, import.meta.url), 'utf8')))).join('\n');
  const recentStore = await readFile(new URL('../src/features/stickers/recent-store.ts', import.meta.url), 'utf8');
  const emojiData = await readFile(new URL('../src/features/stickers/emoji-data.ts', import.meta.url), 'utf8');
  assert.ok(button.includes('@radix-ui/react-slot')); assert.ok(dialog.includes('@radix-ui/react-dialog'));
  for (const component of [
    'DialogTrigger asChild', 'DialogContent', 'DialogClose asChild', '<Input', '<Badge', '<Button', '<Card',
    '<Alert', '<Empty', '<Separator', '<Label', '<Textarea', '<Sheet', '<SheetContent', '<DropdownMenu',
    '<DropdownMenuTrigger asChild', '<DropdownMenuContent', '<DropdownMenuItem',
  ]) assert.ok(surface.includes(component), component);
  assert.equal(surface.includes('<dialog'), false); assert.equal(button.includes('disabled:opacity-50'), false);
  for (const file of ['sheet.tsx', 'dropdown-menu.tsx', 'progress.tsx', 'popover.tsx']) {
    const source = await readFile(new URL(`../src/shared/ui/${file}`, import.meta.url), 'utf8');
    assert.ok(source.includes('from "radix-ui"'), `${file} uses the official Radix primitives`);
    assert.ok(source.includes('@/shared/lib/utils'), `${file} uses the project cn alias`);
    assert.equal(source.includes('from "cn"'), false, `${file} must not add a second cn package`);
    assert.ok(source.includes('data-slot='), `${file} keeps shadcn data slots`);
  }
  assert.ok(surface.includes('ContactsWorkspace'));
  for (const component of ['<Popover', '<PopoverTrigger', '<PopoverContent', '<Progress', '<Dialog', '<Alert', '<Avatar', '<AvatarImage']) {
    assert.ok(filesSurface.includes(component), component);
  }
  assert.equal(/favorite|收藏|我的表情|最近使用|emoji/i.test(filesSurface), false, 'im-files exposes no favorites/Unicode emoji UI');
  assert.equal(/\bfetch\(|new WebSocket|dangerouslySetInnerHTML|<a\s+download/.test(filesSurface), false, 'Files UI stays on narrow Main IPC and React text');
  for (const component of ['<Popover', '<Progress', '<ConfirmDialog', '<Alert', '<Input', '<Button']) {
    assert.ok(stickerSurface.includes(component), `stickers use ${component}`);
  }
  assert.equal(stickerSurface.includes('<ScrollArea'), false, 'Radix ScrollArea injects inline styles and is not CSP-safe');
  assert.equal(/shortcode|iframe|GIF 搜索|reaction|商店|命名.*emoji.*目录/i.test(stickerSurface), false, 'stickers M1 has no pack/shop/shortcode/GIF/search/reaction UI');
  assert.equal(/\bfetch\(|new WebSocket|dangerouslySetInnerHTML|<a\s+download/.test(stickerSurface), false, 'stickers UI stays on narrow Main IPC and React text');
  assert.ok(recentStore.includes('indexedDB'));
  assert.equal(recentStore.includes('localStorage'), false, 'recent stickers live in account-keyed IndexedDB, not localStorage');
  assert.equal(recentStore.includes('fetch('), false, 'recent stickers are local-only');
  assert.equal(emojiData.includes('http://') || emojiData.includes('https://'), false, 'emoji data has no remote source');
  assert.ok(app.includes('aria-label="通讯录"'));
  assert.equal(app.includes('disabled aria-label="联系人"'), false, 'contacts navigation is enabled');
  const avatarLookup = "previewAvatars.get(profile?.avatar_url ?? '')";
  assert.ok(surface.includes(avatarLookup), 'only exact preview avatar references are resolved');
  assert.equal(surface.replace(avatarLookup, '').includes('avatar_url'), false, 'raw avatar URLs must not reach renderers');
  const userAvatar = await readFile(new URL('../src/shared/components/user-avatar.tsx', import.meta.url), 'utf8');
  for (const asset of ['penguin', 'portrait', 'sunset']) {
    assert.ok(userAvatar.includes(`import ${asset}Avatar from '../../../assets/preview-avatars/${asset}.jpg'`));
    assert.ok(userAvatar.includes(`['syncwave-preview://avatar/${asset}', ${asset}Avatar]`));
  }
  assert.ok(userAvatar.includes('<AvatarImage src={avatar} alt="" />'));
  const message = await readFile(new URL('../src/shared/ui/message.tsx', import.meta.url), 'utf8');
  const bubble = await readFile(new URL('../src/shared/ui/bubble.tsx', import.meta.url), 'utf8');
  assert.ok(message.includes('data-slot="message"')); assert.ok(bubble.includes('data-slot="bubble"'));
  assert.ok(message.includes('@/shared/lib/utils')); assert.ok(bubble.includes('@/shared/lib/utils'));
  const packageJson = await readFile(new URL('../package.json', import.meta.url), 'utf8');
  assert.equal(packageJson.includes('"cn":'), false, 'use the pnpm cn alias, not an external cn package');
  for (const forbidden of ['antd', '@mui/', 'bootstrap', 'element-plus', 'mantine']) {
    assert.equal(packageJson.includes(forbidden), false, `no second UI framework: ${forbidden}`);
  }
  assert.equal(packageJson.includes('react-dropdown-menu'), false, 'use the existing unified radix-ui dependency');
  const styles = await readFile(new URL('../src/styles.css', import.meta.url), 'utf8');
  assert.match(styles, /--background:\s*oklch\(/);
  assert.match(styles, /--muted-foreground:\s*oklch\(/);
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(styles), false, 'UI must use shadcn semantic tokens, not hand-picked hex colors');
  assert.equal(/\.health-card|\.status-|\.welcome-section|\.main-scroll/.test(styles), false, 'do not reintroduce bespoke visual CSS');
});

test('Files main/preload stay inside the reviewed narrow file and chat surface', async () => {
  const policy = await readFile(new URL('../electron/chat-policy.mjs', import.meta.url), 'utf8');
  const preload = await readFile(new URL('../electron/preload.ts', import.meta.url), 'utf8');
  const main = await readFile(new URL('../electron/main.ts', import.meta.url), 'utf8');
  for (const fragment of [
    '/v1/contacts/requests', '/v1/contacts/blocks/', '/owner-transfer', '/mute-all', '/v1/conversations/',
    'expected_acl_version', 'memberRole', 'roomProfile',
  ]) assert.ok(policy.includes(fragment), fragment);
  for (const forbidden of ["ipcRenderer.send", 'nodeIntegration: true', 'webSecurity: false', 'contextIsolation: false']) {
    assert.equal(preload.includes(forbidden), false, forbidden);
  }
  for (const fragment of ['files:pickUpload', 'files:retryUpload', 'files:readMetadata', 'files:readImage', 'files:saveFile', 'files:cancelOperation']) {
    assert.ok(preload.includes(fragment), fragment);
    assert.ok(main.includes(fragment), fragment);
  }
  for (const fragment of ['/v1/stickers/favorites', 'stickerFavoriteAdd']) {
    assert.ok(policy.includes(fragment), fragment);
  }
  for (const forbidden of ['ipcRenderer.send', 'child_process', 'shell.openExternal', 'fs.readFile']) {
    assert.equal(preload.includes(forbidden), false, forbidden);
  }
  assert.equal(main.includes('clipboard'), false);
  assert.ok(main.includes("img-src 'self' data: blob:"));
  assert.equal(main.includes("connect-src 'self'") || main.includes('connect-src ${connect}'), true);
  assert.ok(main.includes("connect-src ${connect}"));
  assert.equal(/shell\.openExternal|openExternal\(/.test(main), false);
  const filesRuntime = await readFile(new URL('../electron/files-runtime.mjs', import.meta.url), 'utf8');
  const filesHttp = await readFile(new URL('../electron/files-http.mjs', import.meta.url), 'utf8');
  assert.ok(filesRuntime.includes('/v1/file-grants'));
  assert.ok(filesHttp.includes('X-Syncwave-File-Grant'));
  assert.ok(filesRuntime.includes('showOpenDialog'));
  const chatPolicy = policy;
  for (const forbidden of ['/v1/file-grants', '/v1/files', '/internal/v1']) {
    assert.equal(chatPolicy.includes(`'${forbidden}`) || chatPolicy.includes(`"${forbidden}`), false, forbidden);
  }
});
test('strict CSP allows ONLY the reviewed pinned Radix scrollbar stylesheet', async () => {
  const hash = 'nzTgYzXYDNe6BAHiiI7NNlfK8n/auuOAhh2t92YvuXo=';
  const css = await readFile(new URL('fixtures/radix-scroll-lock-2.3.9.css', import.meta.url));
  assert.equal(createHash('sha256').update(css).digest('base64'), hash);
  const require = createRequire(import.meta.url);
  const scroll = createRequire(require.resolve('@radix-ui/react-dialog')).resolve('react-remove-scroll');
  const packagePath = createRequire(scroll).resolve('react-remove-scroll-bar/package.json');
  assert.equal(JSON.parse(await readFile(packagePath, 'utf8')).version, '2.3.9');
  const file = await readFile(path.join(path.dirname(packagePath), 'dist/es2019/component.js'), 'utf8');
  const source = file.slice(file.indexOf('const getStyles = '), file.indexOf('const getCurrentUseCounter')).trim();
  assert.equal(createHash('sha256').update(source).digest('hex'), '0a7278dcd27804055f735e94c7f60d8b82275f6343962045a453b90fbfa94d17');
  for (const filename of ['../index.html', '../electron/main.ts']) {
    const file = await readFile(new URL(filename, import.meta.url), 'utf8');
    assert.ok(file.includes(`style-src 'self' 'sha256-${hash}'`));
    assert.equal(file.includes('unsafe-inline'), false); assert.equal(file.includes('unsafe-eval'), false);
  }
});

test('group chat layout sidebar uses real group management and no reference-only capabilities', async () => {
  const sidebar = await readFile(new URL('../src/features/groups/group-info-sidebar.tsx', import.meta.url), 'utf8');
  const chatPanel = await readFile(new URL('../src/features/chat/chat-panel.tsx', import.meta.url), 'utf8');
  for (const component of ['<Input', '<Button', '<Badge', '<Alert', '<DropdownMenu', '<ConfirmDialog', 'FriendPicker', 'GroupProfileSection', 'GroupAvatarSection']) {
    assert.ok(sidebar.includes(component), `group sidebar uses ${component}`);
  }
  for (const call of [
    'useMembers(', 'useRoomInfo(', 'useProfiles(', 'useContacts(',
    'chatSession.addRoomMember', 'chatSession.removeRoomMember', 'chatSession.muteRoomMember',
    'chatSession.setRoomMemberRole', 'chatSession.transferRoomOwnership', 'chatSession.setRoomMuteAll',
    'chatSession.disbandRoom',
  ]) assert.ok(sidebar.includes(call), `group sidebar preserves ${call}`);
  assert.equal(sidebar.includes('data-member-id='), false, 'wide sidebar does not duplicate the G2 Sheet member/test attributes');
  assert.equal(/群二维码|查找聊天内容|入群需群主|群聊备注|我在本群的昵称|语音|视频|麦克风|截图/.test(sidebar), false,
    'reference-only capabilities are not rendered as fake entries');
  assert.equal(/\bfetch\(|new WebSocket|localStorage|dangerouslySetInnerHTML/.test(sidebar), false,
    'group sidebar stays on real TanStack Query/session operations');
  assert.ok(chatPanel.includes('useWideViewport'));
  assert.ok(chatPanel.includes("min-width: 1280px"));
  assert.ok(chatPanel.includes('<GroupInfoSidebar'));
  assert.ok(chatPanel.includes('memberCountText'));
});
