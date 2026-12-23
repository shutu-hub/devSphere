import assert from 'node:assert/strict';
import { mkdtemp, readFile, rmdir, unlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { createAgentAudit } from '../electron/agent-audit.ts';

test('Agent audit serializes only diagnostics and bounds the local JSONL file', async t => {
  const directory = await mkdtemp(path.join(tmpdir(), 'syncwave-agent-audit-'));
  const file = path.join(directory, 'agent-audit.jsonl');
  t.after(async () => {
    await unlink(file).catch(error => { if (error.code !== 'ENOENT') throw error; });
    await rmdir(directory);
  });
  const record = createAgentAudit(file);
  const tool = { kind: 'tool', tool: 'read_selected_messages', decision: 'allowed', resultBytes: 64, durationMs: 5.4 };
  await Promise.all([
    record({ kind: 'run', state: 'started', durationMs: 0, prompt: 'private fixture prompt' }),
    record({ ...tool, body: 'private fixture body', key: 'secret fixture key', threadId: 'private fixture ID' }),
  ]);
  const readEntries = async () => (await readFile(file, 'utf8')).trim().split('\n').map(line => {
    const { at, ...entry } = JSON.parse(line);
    assert.ok(Number.isFinite(Date.parse(at)));
    return entry;
  });
  assert.deepEqual(await readEntries(), [
    { kind: 'run', state: 'started', durationMs: 0 },
    { ...tool, durationMs: 5 },
  ]);

  await writeFile(file, 'old'.repeat(100000));
  const denied = { kind: 'tool', tool: 'unsupported', decision: 'denied', resultBytes: 0, durationMs: 3 };
  await record(denied);
  assert.deepEqual(await readEntries(), [denied]);
});
