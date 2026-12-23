import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdtemp, readdir, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { CODEX_RUNTIME_NAME, CodexClient, verifyCodexRuntime } from '../electron/agent-codex-client.ts';

test('trusted Windows runtime accepts local JSONL, closes, and keeps a temporary source out of saved history', { timeout: 40000 }, async t => {
  const executable = process.env.SYNCWAVE_TEST_CODEX_RUNTIME;
  assert.ok(executable, 'provide the pinned OpenAI Windows release executable');
  const profile = await mkdtemp(path.join(tmpdir(), 'syncwave-codex-adapter-'));
  const wrongExecutable = path.join(profile, CODEX_RUNTIME_NAME);
  await writeFile(wrongExecutable, 'invalid candidate -- never spawned');
  assert.equal(await verifyCodexRuntime(wrongExecutable), false);
  let closed = false;
  let loginReady = false;
  const localKey = `sk-syncwave-local-only-${randomBytes(18).toString('hex')}`;
  const client = await CodexClient.open({
    executable, profile, key: localKey,
    onNotification(method, params) {
      if (method === 'account/login/completed') loginReady = params.success === true;
    },
    onClosed() { closed = true; },
    handleTool: async () => { throw new Error('No chat grant was issued'); },
  });
  t.after(() => client.close());
  assert.equal(loginReady, true, 'open must settle after account policy refresh');
  const created = await client.request('thread/start', {
    cwd: path.join(profile, 'workspace'), ephemeral: true, sandbox: 'read-only', approvalPolicy: 'never',
    isolatedDynamicTools: true, environments: [], baseInstructions: 'Test-only isolated thread.',
    developerInstructions: 'No tool access in this fixture.', dynamicTools: [],
  });
  assert.equal(created.thread.ephemeral, true);
  assert.equal(created.thread.path, null);
  const marker = `syncwave-temporary-${randomBytes(20).toString('hex')}`;
  await client.request('thread/inject_items', {
    threadId: created.thread.id, items: [{ type: 'message', role: 'user', content: [{ type: 'input_text', text: marker }] }],
  });
  const threads = await client.request('thread/list', { limit: 10 });
  assert.ok(!threads.data.some(thread => thread.id === created.thread.id));
  await client.close();
  assert.equal(closed, true);
  await assert.rejects(client.request('thread/list', {}), /agent_runtime_closed/);

  for (const entry of await readdir(profile, { withFileTypes: true, recursive: true })) {
    if (!entry.isFile() || entry.name === CODEX_RUNTIME_NAME) continue;
    const bytes = await readFile(path.join(entry.parentPath, entry.name));
    assert.equal(bytes.includes(marker), false, 'temporary source must not appear in profile or logs');
    assert.equal(bytes.includes(localKey), false, 'ephemeral API-key authentication must not leave a plaintext key');
  }
});
