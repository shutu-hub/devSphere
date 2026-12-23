import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

// Run explicitly: node --test tests/fixtures/negative-baseline.test.mjs
// This is an intentional failing rule baseline, not part of the normal pnpm test glob.
test('negative baseline: a mismatched CSP hash must be rejected by the rule', async () => {
  const hash = 'intentional-baseline-mismatch';
  const main = await readFile(new URL('../../electron/main.ts', import.meta.url), 'utf8');
  assert.ok(main.includes(`style-src 'self' 'sha256-${hash}'`), 'wrong CSP hash must fail');
});
