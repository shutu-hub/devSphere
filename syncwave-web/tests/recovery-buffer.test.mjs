import test from 'node:test';
import assert from 'node:assert/strict';
import {
  RECOVERY_MAX_AGE_MS,
  RECOVERY_MAX_BYTES,
  RECOVERY_MAX_FRAMES,
  appendRecoveryFrame,
  drainRecoveryBuffer,
  emptyRecoveryBuffer,
  recoveryBufferOverflow,
} from '../src/features/chat/model/recovery-buffer.ts';

const frame = (index, at = 0, extra = '') => ({ connectionId: 'connection-1', frame: `${index}${extra}`, at });

test('recovery buffer bounds frame count, bytes and age', () => {
  let buffer = emptyRecoveryBuffer();
  for (let index = 0; index < RECOVERY_MAX_FRAMES; index += 1) {
    const result = appendRecoveryFrame(buffer, frame(index));
    assert.equal(result.overflow, null);
    buffer = result.buffer;
  }
  assert.equal(appendRecoveryFrame(buffer, frame(999)).overflow, 'frames');
  assert.equal(recoveryBufferOverflow(buffer, RECOVERY_MAX_AGE_MS + 1), 'age');

  let bytes = emptyRecoveryBuffer();
  const big = 'x'.repeat(65536);
  for (let index = 0; index < 16; index += 1) {
    const result = appendRecoveryFrame(bytes, { connectionId: 'connection-1', frame: big, at: 0 });
    assert.equal(result.overflow, null);
    bytes = result.buffer;
  }
  assert.equal(bytes.bytes, RECOVERY_MAX_BYTES);
  assert.equal(appendRecoveryFrame(bytes, { connectionId: 'connection-1', frame: big, at: 0 }).overflow, 'bytes');

  const old = appendRecoveryFrame(emptyRecoveryBuffer(), frame(1, 0));
  assert.equal(appendRecoveryFrame(old.buffer, frame(2, RECOVERY_MAX_AGE_MS + 1)).overflow, 'age');
});

test('draining a recovery buffer clears it for the next baseline', () => {
  const result = appendRecoveryFrame(emptyRecoveryBuffer(), frame(1, 0));
  const drained = drainRecoveryBuffer(result.buffer);
  assert.equal(drained.frames.length, 1);
  assert.equal(drained.buffer.frames.length, 0);
  assert.equal(drained.buffer.bytes, 0);
});
