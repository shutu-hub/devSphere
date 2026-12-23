import test from 'node:test';
import assert from 'node:assert/strict';
import { utf8ByteLength } from '../src/shared/lib/bytes.ts';

test('utf8 byte length counts Chinese and ASCII text as UTF-8', () => {
  assert.equal(utf8ByteLength(''), 0);
  assert.equal(utf8ByteLength('abc'), 3);
  assert.equal(utf8ByteLength('同频'), 6);
});
