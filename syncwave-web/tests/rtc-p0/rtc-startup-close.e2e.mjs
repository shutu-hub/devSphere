import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdtemp, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { _electron as electron } from 'playwright';

test('closing the packaged main window reclaims an in-progress RTC startup window', { timeout: 20000 }, async t => {
  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE;
  assert.ok(executablePath);
  const profile = await mkdtemp(path.join(tmpdir(), 'syncwave-rtc-startup-close-'));
  const proofFile = path.join(profile, 'startup-close.json');
  const env = { ...process.env, SYNCWAVE_RTC_SIGNAL_ORIGINS: 'wss://127.0.0.1:9' };
  delete env.SYNCWAVE_DEV_URL;
  delete env.ELECTRON_RUN_AS_NODE;
  const app = await electron.launch({ executablePath, args: [`--user-data-dir=${profile}`], env });
  t.after(() => app.close().catch(() => {}));
  const child = app.process();
  const exited = once(child, 'exit');
  await app.evaluate(async ({ BrowserWindow }, file) => {
    const { writeFileSync } = process.getBuiltinModule('node:fs');
    const until = performance.now() + 4000;
    while (performance.now() < until) {
      const windows = BrowserWindow.getAllWindows();
      const owner = windows.find(window => window.isVisible());
      const auxiliary = windows.find(window => window !== owner);
      const started = performance.getEntriesByName('rtc-warmup-start').length === 1;
      if (windows.length === 2 && owner && auxiliary && started && !performance.getEntriesByName('rtc-warmup-ready').length) {
        owner.once('closed', () => writeFileSync(file, JSON.stringify({ destroyedOnClose: auxiliary.isDestroyed(),
          completedBeforeClose: performance.getEntriesByName('rtc-warmup-ready').length > 0 })));
        setTimeout(() => owner.close(), 20);
        return;
      }
      await new Promise(resolve => setTimeout(resolve, 10));
    }
    throw new Error('no window close was exercised during RTC startup');
  }, proofFile);
  const [code, signal] = await exited;
  const proof = JSON.parse(await readFile(proofFile, 'utf8'));
  console.log(`rtc_startup_close=${JSON.stringify({ code, signal, ...proof })}`);
  assert.deepEqual(proof, { destroyedOnClose: true, completedBeforeClose: false });
  assert.equal(code, 0);
});
