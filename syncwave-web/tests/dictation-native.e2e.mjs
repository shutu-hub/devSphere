import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

test('Windows native hotkey uses only the verified external selection', { timeout: 45_000 }, async () => {
  const executable = process.env.SYNCWAVE_TEST_DICTATION_NATIVE;
  assert.ok(process.platform === 'win32' && executable, 'The Windows x64 native helper must be configured');
  const fixture = fileURLToPath(new URL('./fixtures/dictation-win32-target.ps1', import.meta.url));
  const helper = spawn(executable, [], { windowsHide: true });
  const messages = [];
  helper.stdout.setEncoding('utf8');
  helper.stderr.resume();
  helper.stdin.on('error', () => {});
  let failure;
  helper.once('error', error => { failure = error.message; });
  createInterface({ input: helper.stdout }).on('line', line => messages.push(JSON.parse(line)));
  const send = value => helper.stdin.write(`${JSON.stringify(value)}\n`);
  async function read(predicate) {
    const deadline = performance.now() + 7500;
    while (performance.now() < deadline) {
      assert.equal(failure, undefined);
      const index = messages.findIndex(predicate);
      if (index >= 0) return messages.splice(index, 1)[0];
      if (helper.exitCode !== null) break;
      await delay(20);
    }
    assert.fail(`Missing native message, pending types: ${messages.map(event => event.type).join(', ')}`);
  }
  try {
    await read(event => event.type === 'ready');
    send({ operation: 'bind', request: 1, id: 1, modifiers: 3, key: 120 });
    assert.equal((await read(event => event.type === 'binding')).ok, true);
    for (const kind of ['Edit', 'RichEdit', 'Password', 'Switch']) {
      const output = [];
      const shell = process.env.SYNCWAVE_TEST_PWSH || 'pwsh.exe';
      const window = spawn(shell, ['-NoProfile', '-STA', '-File', fixture, kind], { windowsHide: true });
      let windowError;
      const exit = new Promise(resolve => {
        window.once('exit', resolve);
        window.once('error', error => { windowError = error.message; resolve(-1); });
      });
      window.stderr.resume();
      createInterface({ input: window.stdout }).on('line', line => output.push(line));
      try {
        const trigger = await read(event => event.type === 'trigger');
        assert.equal(trigger.allowed, kind !== 'Password', kind);
        if (trigger.allowed) {
          await read(event => event.type === 'release' && event.target === trigger.target);
          if (kind === 'Switch') await delay(550);
          send({ operation: 'insert', target: trigger.target, text: 'syncwave' });
          const result = await read(event => event.type === 'insert' && event.target === trigger.target);
          assert.equal(result.result, kind === 'Switch' ? 'copy' : 'inserted', kind);
        } else {
          send({ operation: 'clear', target: trigger.target });
        }
        assert.equal(await exit, 0, windowError);
        assert.deepEqual(output, kind === 'Switch' || kind === 'Password' ? ['unchanged'] : ['changed']);
        console.log(`${kind} passed`);
      } catch (error) {
        throw new Error(`${kind}: ${output.join(', ')}`, { cause: error });
      } finally {
        if (window.exitCode === null) window.kill();
      }
    }
  } finally {
    if (helper.exitCode === null) {
      send({ operation: 'exit' });
      helper.stdin.end();
    }
  }
});
