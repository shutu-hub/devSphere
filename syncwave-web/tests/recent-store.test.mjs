import test from 'node:test';
import assert from 'node:assert/strict';
import {
  RECENT_STICKER_LIMIT,
  normalizeRecentEntries,
  pushRecentEntry,
  removeRecentEntry,
} from '../src/features/stickers/recent-store.ts';

test('local recent stickers are bounded, deduplicated, newest first, and account-agnostic pure rules', () => {
  assert.equal(RECENT_STICKER_LIMIT, 27);
  let entries = [];
  for (let index = 0; index < 30; index += 1) {
    entries = pushRecentEntry(entries, {
      kind: 'image', fileId: String(9007199254740993000n + BigInt(index)),
    });
  }
  assert.equal(entries.length, 27);
  assert.equal(entries[0].fileId, String(9007199254740993029n));
  assert.equal(entries.at(-1).fileId, String(9007199254740993003n));
  entries = pushRecentEntry(entries, { kind: 'unicode', value: '😀' });
  entries = pushRecentEntry(entries, { kind: 'unicode', value: '😀' });
  assert.equal(entries[0].value, '😀');
  assert.equal(entries.filter(entry => entry.kind === 'unicode' && entry.value === '😀').length, 1);
  const atLimitBeforeDuplicate = entries.length;
  entries = pushRecentEntry(entries, entries.at(-1));
  assert.equal(entries.length, atLimitBeforeDuplicate);
  assert.deepEqual(normalizeRecentEntries([
    { kind: 'image', fileId: '01' }, { kind: 'image', fileId: 'x' },
    { kind: 'unicode', value: '😀', extra: true }, { kind: 'unknown', value: 'x' },
  ]), [{ kind: 'unicode', value: '😀' }]);
  assert.deepEqual(removeRecentEntry(entries, { kind: 'unicode', value: '😀' })
    .some(entry => entry.kind === 'unicode' && entry.value === '😀'), false);
});
