import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdir, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import path from 'node:path';
import { chromium } from 'playwright';

const [executablePath, outputPath] = process.argv.slice(2);
assert.ok(executablePath && outputPath, 'Chromium executable and fixture output directory are required');

const profiles = [
  { name: 'camera-180p', width: 320, height: 180, fps: 25, bitrate: 180_000 },
  { name: 'camera-360p', width: 640, height: 360, fps: 25, bitrate: 500_000 },
  { name: 'camera-720p', width: 1280, height: 720, fps: 25, bitrate: 1_200_000 },
  { name: 'screen-720p', width: 1280, height: 720, fps: 10, bitrate: 1_000_000 },
];
const seconds = 2;
const fixture = createServer((_request, response) => {
  response.setHeader('Content-Type', 'text/html; charset=utf-8');
  response.end('<!doctype html><title>RTC media load fixture</title>');
});
await new Promise((resolve, reject) => {
  fixture.once('error', reject);
  fixture.listen(0, '127.0.0.1', resolve);
});
let browser;
try {
  browser = await chromium.launch({ executablePath, timeout: 10000 });
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${fixture.address().port}/`, { timeout: 5000 });
  const videos = await page.evaluate(async ({ profiles, seconds }) => {
    const fixtures = [];
    for (const profile of profiles) {
      const { name, width, height, fps, bitrate } = profile;
      const config = { codec: 'vp8', width, height, framerate: fps, bitrate, latencyMode: 'realtime',
        hardwareAcceleration: 'prefer-software' };
      if (!(await VideoEncoder.isConfigSupported(config)).supported) throw new Error(`Unsupported video fixture ${name}`);

      const frames = [];
      const canvas = new OffscreenCanvas(width, height);
      const context = canvas.getContext('2d');
      let codecError;
      const encoder = new VideoEncoder({ output: frame => frames.push(frame), error: error => { codecError = error; } });
      encoder.configure(config);
      const frameUs = 1_000_000 / fps;
      for (let index = 0; index < fps * seconds; ++index) {
        const gradient = context.createLinearGradient(0, 0, width, height);
        gradient.addColorStop(0, '#1d4263');
        gradient.addColorStop(1, '#813858');
        context.fillStyle = gradient;
        context.fillRect(0, 0, width, height);
        context.fillStyle = '#a3dc60';
        context.fillRect((index * 11) % (width / 2), (index * 7) % (height / 2), width / 3, height / 3);
        context.fillStyle = '#ffffff';
        context.font = `${Math.floor(height / 7)}px sans-serif`;
        context.fillText(`${name} ${index}`, 8, height - 8);
        const frame = new VideoFrame(canvas, { timestamp: index * frameUs, duration: frameUs });
        encoder.encode(frame, { keyFrame: index % fps === 0 });
        frame.close();
      }
      await encoder.flush();
      encoder.close();
      if (codecError) throw codecError;

      const decoded = [];
      const decoder = new VideoDecoder({
        output: frame => {
          decoded.push([frame.timestamp, frame.displayWidth, frame.displayHeight]);
          frame.close();
        },
        error: error => { codecError = error; },
      });
      decoder.configure({ codec: 'vp8', codedWidth: width, codedHeight: height, hardwareAcceleration: 'prefer-software' });
      for (const frame of frames) decoder.decode(frame);
      await decoder.flush();
      decoder.close();
      if (codecError || frames.length !== fps * seconds || decoded.length !== frames.length ||
          frames[0]?.type !== 'key' || decoded.some(([timestamp, decodedWidth, decodedHeight], index) =>
            timestamp !== index * frameUs || decodedWidth !== width || decodedHeight !== height)) {
        throw codecError ?? new Error(`VP8 decode verification failed for ${name}`);
      }

      fixtures.push({ name, profile, codec: 'video/VP8', decodedFrames: decoded.length,
        packets: frames.map(frame => {
          const data = new Uint8Array(frame.byteLength);
          frame.copyTo(data);
          return { durationUs: frameUs, keyframe: frame.type === 'key', data: data.toBase64() };
        }) });
    }
    return fixtures;
  }, { profiles, seconds });

  const audio = await page.evaluate(async (seconds) => {
    const config = { codec: 'opus', sampleRate: 48000, numberOfChannels: 1, bitrate: 48_000 };
    if (!(await AudioEncoder.isConfigSupported(config)).supported) throw new Error('Unsupported Opus fixture');
    const chunks = [];
    let decoderConfig;
    let codecError;
    const encoder = new AudioEncoder({
      output: (chunk, metadata) => {
        chunks.push(chunk);
        decoderConfig ??= metadata?.decoderConfig;
      },
      error: error => { codecError = error; },
    });
    encoder.configure(config);
    const frameUs = 20_000;
    const frameSamples = config.sampleRate / 50;
    for (let frameIndex = 0; frameIndex < seconds * 50; ++frameIndex) {
      const data = new Float32Array(frameSamples);
      for (let index = 0; index < data.length; ++index) {
        const position = (frameIndex * frameSamples + index) / config.sampleRate;
        data[index] = 0.22 * Math.sin(2 * Math.PI * 440 * position) + 0.08 * Math.sin(2 * Math.PI * 660 * position);
      }
      const frame = new AudioData({ format: 'f32-planar', sampleRate: config.sampleRate, numberOfFrames: frameSamples,
        numberOfChannels: 1, timestamp: frameIndex * frameUs, data });
      encoder.encode(frame);
      frame.close();
    }
    await encoder.flush();
    encoder.close();
    const packetCount = seconds * 50;
    if (codecError || !decoderConfig || chunks.length < packetCount) throw codecError ?? new Error('Opus encoding incomplete');
    // Retain an exact RTP playback interval, excluding the extra flush packet.
    const replay = chunks.slice(0, packetCount);

    let decodedFrames = 0;
    let energy = 0;
    const decoder = new AudioDecoder({
      output: frame => {
        const samples = new Float32Array(frame.numberOfFrames);
        frame.copyTo(samples, { planeIndex: 0, format: 'f32-planar' });
        decodedFrames += frame.numberOfFrames;
        for (const sample of samples) energy += sample * sample;
        frame.close();
      },
      error: error => { codecError = error; },
    });
    decoder.configure(decoderConfig);
    for (const chunk of replay) decoder.decode(chunk);
    await decoder.flush();
    decoder.close();
    const rms = Math.sqrt(energy / decodedFrames);
    const expected = seconds * config.sampleRate;
    if (codecError || decodedFrames < expected - frameSamples || decodedFrames > expected || !(rms > 0.05)) {
      throw codecError ?? new Error(`Opus decode verification failed: ${decodedFrames} frames, RMS ${rms}`);
    }
    return { name: 'voice', codec: 'audio/opus', profile: config, decodedFrames, rms,
      packets: replay.map(chunk => {
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        return { durationUs: frameUs, keyframe: true, data: data.toBase64() };
      }) };
  }, seconds);

  await mkdir(outputPath, { recursive: true });
  const manifest = { chromium: browser.version(), seconds, fixtures: [] };
  for (const { packets, ...metadata } of [audio, ...videos]) {
    const file = `${metadata.name}.json`;
    const body = JSON.stringify({ ...metadata, packets });
    await writeFile(path.join(outputPath, file), body);
    const payloadBytes = packets.reduce((sum, packet) => sum + Buffer.byteLength(packet.data, 'base64'), 0);
    manifest.fixtures.push({ ...metadata, file, samples: packets.length, bytes: Buffer.byteLength(body),
      payloadBytes, actualBitrateBps: Math.round(payloadBytes * 8 / seconds),
      sha256: createHash('sha256').update(body).digest('hex') });
  }
  const json = JSON.stringify(manifest, null, 2);
  await writeFile(path.join(outputPath, 'manifest.json'), json);
  console.log(json);
} finally {
  await browser?.close();
  await new Promise(resolve => fixture.close(resolve));
}
