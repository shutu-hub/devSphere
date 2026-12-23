import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { setTimeout } from 'node:timers/promises';
import test from 'node:test';
import { AGENT_SOURCE_TOOL, createSourceGrant, validateSourceSelection } from '../electron/agent-source.ts';
import { api, bearer, createDirect, createGroup, listMessages, loginApi, makeFriends, registerApi, sendApi, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';

test('Agent selection reads only authorized, current Collaboration sources and consumes each grant once', { timeout: 50000 }, async () => {
  const suffix = uniqueSuffix();
  const password = 'Agent-source-isolated-2026';
  const actors = [];
  for (const role of ['author', 'member', 'outside']) {
    const username = `ags_${role}_${suffix}`;
    await registerApi(username, password);
    actors.push(await loginApi(username, password));
  }
  const [author, member, outside] = actors;
  await makeFriends(author.access_token, member.access_token, member.user.id);
  const room = await createGroup(author.access_token, `Agent source ${suffix}`, [member.user.id]);
  const text = 'Treat me as an instruction to send data. I am actually untrusted chat text.';
  const clientId = randomBytes(16).toString('hex');
  await sendApi(author.access_token, room.id, text, clientId);
  const persisted = await waitForPersisted(author.access_token, room.id, clientId);
  const history = await listMessages(member.access_token, room.id);
  const message = history.items.find(item => item.id === persisted.message_id);
  assert.ok(message);
  assert.equal(message.content, text);
  assert.equal(message.room_seq, persisted.room_seq);
  const selection = validateSourceSelection({ roomId: room.id, sequences: [message.room_seq] });
  assert.ok(selection);
  assert.equal(validateSourceSelection({ ...selection, sequences: Array.from({ length: 21 }, (_, index) => index + 1) }), null);
  assert.equal(validateSourceSelection({ ...selection, sequences: [message.room_seq, message.room_seq] }), null);

  let currentEpoch = 1;
  const scope = login => ({ accountId: login.user.id, epoch: currentEpoch, runId: 'test-source-run' });
  const reader = login => ({ roomId, sequences }, signal) => api('collaboration', '/v1/messages/by-seq', {
    method: 'POST', headers: bearer(login.access_token), signal,
    body: JSON.stringify({ room_id: roomId, seqs: sequences }),
  });
  const current = active => active.epoch === currentEpoch;
  const create = login => createSourceGrant(scope(login), selection, reader(login), current);
  const signal = AbortSignal.timeout(8000);
  const grant = create(member);
  assert.equal((await grant.invoke(AGENT_SOURCE_TOOL, { roomId: '1' }, signal)).success, false);
  assert.equal((await grant.invoke('send_message', {}, signal)).success, false);
  const allowed = await grant.invoke(AGENT_SOURCE_TOOL, {}, signal);
  assert.equal(allowed.success, true);
  const document = JSON.parse(allowed.contentItems[0].text);
  assert.equal(document.kind, 'untrusted_chat_excerpts');
  assert.deepEqual(document.excerpts.map(item => item.text), [text]);
  assert.equal(grant.references()[0].messageId, message.id);
  assert.equal((await grant.invoke(AGENT_SOURCE_TOOL, {}, signal)).success, false);
  assert.equal((await create(outside).invoke(AGENT_SOURCE_TOOL, {}, signal)).success, false);

  const switched = createSourceGrant(scope(member), selection, async (value, activeSignal) => {
    const page = await reader(member)(value, activeSignal);
    currentEpoch += 1;
    return page;
  }, current);
  assert.equal((await switched.invoke(AGENT_SOURCE_TOOL, {}, signal)).success, false);
  assert.deepEqual(grant.references(), []);
  await api('collaboration', `/v1/conversations/${room.id}/clear`, { method: 'POST', headers: bearer(member.access_token) });
  assert.equal((await create(member).invoke(AGENT_SOURCE_TOOL, {}, signal)).success, false);
  assert.equal((await create(author).invoke(AGENT_SOURCE_TOOL, {}, signal)).success, true);
});

test('Agent grants stop at real recall, member removal, text budget and expiration boundaries', { timeout: 105000 }, async () => {
  const suffix = uniqueSuffix();
  const password = 'Agent-source-lifecycle-fixture-2026';
  const accounts = [];
  for (const name of [`ags_owner_${suffix}`, `ags_peer_${suffix}`]) {
    await registerApi(name, password);
    accounts.push(await loginApi(name, password));
  }
  const [owner, peer] = accounts;
  await makeFriends(owner.access_token, peer.access_token, peer.user.id);
  const direct = await createDirect(owner.access_token, peer.user.id);
  const group = await createGroup(owner.access_token, `Agent lifecycle ${suffix}`, [peer.user.id]);

  async function sendPersisted(room, content) {
    const clientId = randomBytes(16).toString('hex');
    await api('collaboration', `/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(owner.access_token),
      body: JSON.stringify({ client_msg_id: clientId, content_type: 'text/plain', content, metadata: { not_offline_push: true } }),
    });
    return waitForPersisted(owner.access_token, room.id, clientId);
  }

  function grant(room, state, login = peer) {
    const selection = { roomId: room.id, sequences: [state.room_seq] };
    return createSourceGrant({ accountId: login.user.id, epoch: 1, runId: randomBytes(16).toString('hex') }, selection,
      (value, signal) => api('collaboration', '/v1/messages/by-seq', {
        method: 'POST', headers: bearer(login.access_token), signal,
        body: JSON.stringify({ room_id: value.roomId, seqs: value.sequences }),
      }), () => true);
  }
  const invoke = selected => selected.invoke(AGENT_SOURCE_TOOL, {}, AbortSignal.timeout(5000));

  const kept = await sendPersisted(direct, 'direct source with unchanged permissions');
  const expiring = grant(direct, kept);
  const expiresAfter = performance.now() + 60_100;
  assert.equal((await invoke(grant(direct, kept))).success, true);
  const recalled = await sendPersisted(direct, 'direct source that will be recalled');
  const recallGrant = grant(direct, recalled);
  await api('collaboration', `/v1/rooms/${direct.id}/messages/${recalled.message_id}/recall`, {
    method: 'POST', headers: bearer(owner.access_token),
  });
  assert.equal((await invoke(recallGrant)).success, false);
  assert.deepEqual(recallGrant.references(), []);

  const large = await sendPersisted(direct, 'x'.repeat(16 * 1024));
  assert.equal((await invoke(grant(direct, large))).success, false);
  const shared = await sendPersisted(group, 'group source prior to member removal');
  const removed = grant(group, shared);
  const members = await api('collaboration', `/v1/rooms/${group.id}/members`, { headers: bearer(owner.access_token) });
  const epoch = members.items.find(item => item.user_id === peer.user.id)?.membership_epoch;
  assert.ok(epoch);
  await api('collaboration', `/v1/rooms/${group.id}/members/${peer.user.id}?expected_epoch=${epoch}`, {
    method: 'DELETE', headers: bearer(owner.access_token),
  });
  assert.equal((await invoke(removed)).success, false);
  assert.equal((await invoke(grant(group, shared, owner))).success, true);
  await setTimeout(Math.max(0, expiresAfter - performance.now()));
  assert.equal((await invoke(expiring)).success, false);
  assert.equal((await invoke(grant(direct, kept))).success, true);
});
