import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spsFromH264Frame } from './h264-sps.mjs';

test('reads a real-layout SPS among Annex B parameter and slice NAL units', () => {
  const data = Uint8Array.from([0, 0, 0, 1, 0x67, 0x64, 0, 0x0d, 10,
    0, 0, 1, 0x68, 1, 2, 0, 0, 1, 0x65, 3, 4]);
  assert.deepEqual(spsFromH264Frame(data), { format: 'annex-b', sps: ['64000d'] });
});

test('checks the full length-prefixed input before reporting the SPS', () => {
  const data = Uint8Array.from([0, 0, 0, 5, 0x67, 0x42, 0xc0, 0x15, 7, 0, 0, 0, 2, 0x65, 1]);
  assert.deepEqual(spsFromH264Frame(data), { format: 'avcc', sps: ['42c015'] });
  assert.deepEqual(spsFromH264Frame(data.subarray(0, data.length - 1)), { format: 'unknown', sps: [] });
});
