import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { setTimeout } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import test from 'node:test';
import { bearer, listMessages, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { createFixtureGroup } from './chat-candidate-fixture.mjs';

const run = promisify(execFile);

test('retiring a published pack blocks new sends and preserves authorized history', { timeout: 90000 }, async t => {
  const controlScript = process.env.SYNCWAVE_TEST_STICKER_CATALOG_CONTROL;
  assert.ok(controlScript, 'point SYNCWAVE_TEST_STICKER_CATALOG_CONTROL at the authorized isolated fixture controller');
  for (const port of ['17001', '17002', '17005']) {
    assert.ok(![services.identity, services.collaboration, services.files]
      .some(address => new URL(address).port === port), 'catalog withdrawal must run on isolated test endpoints');
  }

  const source = new URL('../../syncwave-rust/deploy/sticker-packs/fluent-v1/', import.meta.url);
  const controller = (mode, value) => run('pwsh', ['-NoProfile', '-File', controlScript, '-Mode', mode, '-Value', value], {
    timeout: 20000, windowsHide: true,
  });
  const publish = () => controller('sticker-publish', fileURLToPath(source));
  await publish();

  const password = 'Catalog retirement test password 2026+';
  const suffix = uniqueSuffix();
  const identities = [];
  for (const role of ['a', 'b', 'c', 'x']) {
    const name = `packend_${role}_${suffix}`;
    await registerApi(name, password);
    identities.push(await loginApi(name, password));
  }
  const [author, member, leaving, outsider] = identities;
  for (const peer of [member, leaving]) {
    await makeFriends(author.access_token, peer.access_token, peer.user.id);
  }
  const room = await createFixtureGroup(author.access_token, `退役套装 ${suffix}`, [member.user.id, leaving.user.id]);
  const catalog = async () => {
    const response = await fetch(`${services.files}/v1/sticker-packs`, { headers: bearer(author.access_token) });
    assert.equal(response.status, 200);
    return (await response.json()).packs;
  };
  const before = await catalog();
  await publish();
  assert.deepEqual(await catalog(), before, 'repeated publish keeps all asset references and order');
  const pack = before.find(entry => entry.slug === 'fluent-everyday');
  const item = pack.items.find(entry => entry.title === '庆祝');
  const thumbnail = `${services.files}/v1/sticker-packs/items/${item.file_id}/thumbnail`;
  const content = `${services.files}/v1/files/${item.file_id}/content`;
  assert.equal((await fetch(thumbnail)).status, 401);
  assert.equal((await fetch(thumbnail, { headers: bearer(author.access_token) })).status, 200);
  assert.equal((await fetch(content, { headers: bearer(author.access_token) })).status, 404);

  const send = (id, contentType = 'sticker') => fetch(`${services.collaboration}/v1/rooms/${room.id}/messages`, {
    method: 'POST', headers: bearer(author.access_token),
    body: JSON.stringify({ client_msg_id: id, content_type: contentType, content: JSON.stringify({ file_id: item.file_id }) }),
  });
  const expectUnavailable = async response => {
    assert.equal(response.status, 409);
    assert.equal((await response.json()).error.code, 'file_unavailable');
  };
  const clientId = randomBytes(16).toString('hex');
  await expectUnavailable(await send(randomBytes(16).toString('hex'), 'image'));
  const accepted = await send(clientId);
  assert.equal(accepted.status, 200);
  const { message_id: messageId } = await accepted.json();
  let history;
  for (let attempt = 0; attempt < 25; attempt += 1) {
    history = await listMessages(member.access_token, room.id);
    if (history.items.some(message => message.id === messageId)) break;
    await setTimeout(100);
  }
  assert.equal(history.items.filter(message => message.id === messageId).length, 1);

  t.after(async () => {
    await publish();
    assert.deepEqual(await catalog(), before, 'restoring the isolated catalog preserves its published contents');
  });
  await controller('sticker-withdraw', pack.slug);
  assert.equal((await catalog()).some(entry => entry.id === pack.id), false);
  assert.equal((await fetch(thumbnail, { headers: bearer(author.access_token) })).status, 404);
  await expectUnavailable(await send(randomBytes(16).toString('hex')));
  const replay = await send(clientId);
  assert.equal(replay.status, 200);
  assert.equal((await replay.json()).message_id, messageId);

  const requestGrant = async login => {
    const response = await fetch(`${services.collaboration}/v1/file-grants`, {
      method: 'POST', headers: bearer(login.access_token),
      body: JSON.stringify({ items: [{ file_id: item.file_id, context: { kind: 'message', message_id: messageId } }] }),
    });
    assert.equal(response.status, 200);
    return (await response.json()).grants;
  };
  assert.equal((await requestGrant(outsider)).length, 0);
  const [allowed] = await requestGrant(member);
  assert.equal(allowed.file_id, item.file_id);
  const download = login => fetch(content, { headers: { ...bearer(login.access_token), 'X-Syncwave-File-Grant': allowed.grant } });
  assert.equal((await download(outsider)).status, 404);
  const stillVisible = await download(member);
  assert.equal(stillVisible.status, 200);
  const png = await readFile(new URL('fluent-everyday/party_popper.png', source));
  assert.equal(createHash('sha256').update(Buffer.from(await stillVisible.arrayBuffer())).digest('hex'),
    createHash('sha256').update(png).digest('hex'));

  const clear = await fetch(`${services.collaboration}/v1/conversations/${room.id}/clear`, {
    method: 'POST', headers: bearer(member.access_token),
  });
  assert.equal(clear.status, 200);
  assert.equal((await requestGrant(member)).length, 0, 'history clearance also removes new message-file grants');
  assert.equal((await listMessages(member.access_token, room.id)).items.length, 0);
  assert.equal((await requestGrant(author)).length, 1, 'history clearance is scoped to the user who requested it');

  assert.equal((await requestGrant(leaving)).length, 1);
  const detail = await fetch(`${services.collaboration}/v1/rooms/${room.id}`, { headers: bearer(leaving.access_token) });
  assert.equal(detail.status, 200);
  const epoch = (await detail.json()).membership.membership_epoch;
  const leave = await fetch(`${services.collaboration}/v1/rooms/${room.id}/members/${leaving.user.id}?expected_epoch=${epoch}`, {
    method: 'DELETE', headers: bearer(leaving.access_token),
  });
  assert.equal(leave.status, 204);
  assert.equal((await requestGrant(leaving)).length, 0, 'leaving a group removes new authorization for the old sticker message');
});
