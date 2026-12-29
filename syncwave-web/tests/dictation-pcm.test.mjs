import { strict as assert } from 'node:assert';
import { test } from 'node:test';
import { PcmFrames } from '../public/dictation/pcm.mjs';

function capture(rate, input, chunkSize) {
  const blocks = [];
  const encoder = new PcmFrames(rate, buffer => blocks.push(Buffer.from(buffer)));
  for (let i = 0; i < input.length; i += chunkSize) encoder.push(input.subarray(i, i + chunkSize));
  encoder.finish();
  encoder.finish();
  encoder.push(Float32Array.of(1));
  return blocks;
}

test('resampling preserves phase across arbitrary worklet blocks and flushes the short tail once', () => {
  const input = Float32Array.from({ length: 44_183 }, (_, i) => 0.8 * Math.sin(i * 0.13));
  const blocks = capture(44_100, input, 128);
  assert.deepEqual(Buffer.concat(blocks), Buffer.concat(capture(44_100, input, 439)));
  assert.ok(blocks.slice(0, -1).every(block => block.length === 640));
  assert.equal(Buffer.concat(blocks).length, 2 * Math.ceil(input.length * 16_000 / 44_100));
});

test('PCM16 saturates values, removes nonfinite input and keeps little endian byte order', () => {
  const bytes = Buffer.concat(capture(16_000, Float32Array.of(-2, 2, 0.5, NaN), 2));
  assert.deepEqual([0, 2, 4, 6].map(offset => bytes.readInt16LE(offset)), [-32768, 32767, 16384, 0]);
});

test('48 kHz capture materially attenuates tones that would alias into the speech band', () => {
  function rms(tone) {
    const original = Float32Array.from({ length: 4800 }, (_, i) => Math.sin(i * 2 * Math.PI * tone / 48_000));
    const bytes = Buffer.concat(capture(48_000, original, 128));
    let energy = 0;
    for (let offset = 128; offset < bytes.length - 128; offset += 2) energy += bytes.readInt16LE(offset) ** 2;
    return Math.sqrt(energy / ((bytes.length - 256) / 2));
  }
  assert.ok(rms(1000) > 20_000);
  assert.ok(rms(12_000) < rms(1000) / 100);
});
