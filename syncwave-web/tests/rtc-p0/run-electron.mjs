import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomUUID } from 'node:crypto';
import { execFile } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { _electron as electron } from 'playwright';

const here = dirname(fileURLToPath(import.meta.url));
const dependencies = resolve(here, '../../../research/repos/rtc-p0-javascript');
const dependenciesRequire = createRequire(join(dependencies, 'package.json'));
const { AccessToken } = dependenciesRequire('livekit-server-sdk');
const signalUrl = new URL(process.env.SYNCWAVE_RTC_SIGNAL_URL);
assert.equal(signalUrl.hostname, '127.0.0.1');
assert.equal(signalUrl.protocol, 'ws:');
const output = resolve(process.argv[2]);
const apiKey = process.env.SYNCWAVE_RTC_API_KEY;
const apiSecret = process.env.SYNCWAVE_RTC_API_SECRET;
const observationMode = process.env.SYNCWAVE_RTC_OBSERVATION_MODE ?? 'playback';
const packagedApp = process.env.SYNCWAVE_RTC_PACKAGED_APP;
const windowsOutput = observationMode === 'windows-output';
const outputVolume = 0.05;
assert.ok(['playback', 'decoder', 'windows-output'].includes(observationMode));

const scripts = new Map(Object.entries({
  '/livekit.js': await readFile(join(dependencies, 'node_modules/livekit-client/dist/livekit-client.umd.js')),
  '/renderer.js': await readFile(join(here, 'renderer.js')),
}));
const server = createServer((request, response) => {
  response.setHeader('Content-Security-Policy',
    `default-src 'none'; script-src 'self'; connect-src 'self' ${signalUrl.origin}; media-src blob:; object-src 'none'`);
  if (request.url === '/') {
    response.setHeader('Content-Type', 'text/html; charset=utf-8');
    response.end('<!doctype html><title>RTC P0</title><button>Start fixture</button><script src="/livekit.js"></script><script src="/renderer.js"></script>');
  } else if (scripts.has(request.url)) {
    response.setHeader('Content-Type', 'application/javascript');
    response.end(scripts.get(request.url));
  } else {
    response.writeHead(404).end();
  }
});
await new Promise((resolve, reject) => server.listen(0, '127.0.0.1', resolve).once('error', reject));
const fixtureUrl = `http://127.0.0.1:${server.address().port}/`;
const activeApps = [];
const room = `rtc-p0-${randomUUID()}`;
const observations = [];

function mediaObserved({ result, states, audioState, paths }) {
  if (!result || result.decodedFrames < 10 || !result.videoWidth) return false;
  if (!paths.some((path) => path.protocol === 'udp')) return false;
  if (observationMode === 'playback') return result.maxRms > 0.02;
  if (windowsOutput && (audioState.muted || audioState.volume !== outputVolume)) return false;
  // Chromium's cumulative audio energy follows the square of the render gain.
  const outputEnergyScale = windowsOutput ? outputVolume ** 2 : 1;
  return !audioState.paused && audioState.time > 0 && states.some((transport) =>
    transport.counters.some((item) => item.type === 'inbound-rtp' && item.kind === 'audio'
      && item.totalAudioEnergy > 0.01 * outputEnergyScale && item.totalSamplesReceived >= 24_000));
}

async function observeMedia(window, peer) {
  const deadline = performance.now() + 25_000;
  while (performance.now() < deadline) {
    const diagnostics = await window.evaluate(() => window.fixture.diagnostics());
    assert.ok(!diagnostics.result?.error, diagnostics.result?.error);
    if (mediaObserved(diagnostics)) return { peer, ...diagnostics.result, paths: diagnostics.paths, diagnostics };
    await delay(80);
  }
  assert.fail(`Peer ${peer} did not satisfy the ${observationMode} observations over UDP`);
}

async function observeWindowsOutput() {
  const env = { ...process.env };
  delete env.SYNCWAVE_RTC_API_KEY;
  delete env.SYNCWAVE_RTC_API_SECRET;
  const pids = activeApps.map((app) => app.process().pid).join(',');
  const { stdout } = await promisify(execFile)('pwsh', [
    '-NoProfile', '-File', join(here, 'observe-windows-audio.ps1'), '-RootPids', pids,
  ], { env, windowsHide: true, timeout: 15_000 });
  return JSON.parse(stdout);
}

try {
  for (const [identity, frequency] of [['peer-a', 440], ['peer-b', 660]]) {
    const env = { ...process.env, SYNCWAVE_RTC_FIXTURE_URL: fixtureUrl };
    if (process.env.SYNCWAVE_RTC_FIXTURE_RUNTIME) {
      env.SYNCWAVE_RTC_FIXTURE_PROFILE = join(process.env.SYNCWAVE_RTC_FIXTURE_RUNTIME, identity);
      await mkdir(env.SYNCWAVE_RTC_FIXTURE_PROFILE, { recursive: true });
    }
    delete env.SYNCWAVE_RTC_API_SECRET;
    delete env.SYNCWAVE_RTC_API_KEY;
    const app = await electron.launch({
      executablePath: process.env.SYNCWAVE_RTC_ELECTRON_BINARY,
      args: packagedApp ? [] : [process.env.SYNCWAVE_RTC_ELECTRON_MAIN ?? join(here, 'electron-main.cjs')],
      env,
      timeout: 30_000,
    });
    activeApps.push(app);
    if (packagedApp) {
      const launched = await app.evaluate(({ app }) => ({ packaged: app.isPackaged, appPath: app.getAppPath() }));
      assert.equal(launched.packaged, true);
      assert.equal(resolve(launched.appPath).toLowerCase(), resolve(packagedApp).toLowerCase());
    }
    const window = await app.firstWindow();
    await window.waitForFunction(() => window.fixture != null);
    const grant = new AccessToken(apiKey, apiSecret, { identity, ttl: '60s' });
    grant.addGrant({ room, roomJoin: true, canPublish: true, canSubscribe: true, canPublishData: false });
    await window.evaluate((options) => window.fixture.configure(options),
      { frequency, signalUrl: signalUrl.href, token: await grant.toJwt(), windowsOutput, outputVolume });
  }
  const windows = await Promise.all(activeApps.map((app) => app.firstWindow()));
  await Promise.all(windows.map((window) => window.getByRole('button').click()));
  observations.push(...await Promise.all(windows.map((window, index) => observeMedia(window, index + 1))));
  let windowsAudio;
  if (windowsOutput) {
    const playing = await observeWindowsOutput();
    assert.equal(playing.length, 2);
    for (const [index, reading] of playing.entries()) {
      assert.ok(reading.Reads > 0 && reading.Peak > 0.001,
        `Peer ${index + 1} produced no Windows render-session signal: ${JSON.stringify(reading)}`);
    }
    await Promise.all(windows.map((window) => window.evaluate(() => window.fixture.muteRemote(true))));
    await delay(300);
    const muted = await observeWindowsOutput();
    assert.equal(muted.length, 2);
    for (const [index, reading] of muted.entries()) {
      assert.ok(reading.Peak < playing[index].Peak * 0.1,
        `Peer ${index + 1} Windows render-session signal did not drop when muted`);
    }
    windowsAudio = { playing, muted };
  }
  await Promise.all(windows.map((window) => window.evaluate(() => window.fixture.disconnect())));
  await mkdir(output, { recursive: true });
  const runtime = await activeApps[0].evaluate(({ app }) => ({
    electron: process.versions.electron, chrome: process.versions.chrome, isPackaged: app.isPackaged,
  }));
  const report = { scope: 'Electron harness, generated media, isolated upstream LiveKit', observationMode, runtime, observations, windowsAudio };
  await writeFile(join(output, 'electron-media.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report));
} catch (error) {
  const windows = await Promise.allSettled(activeApps.map((app) => app.firstWindow({ timeout: 1000 })));
  const diagnostics = await Promise.allSettled(windows.map((window) =>
    window.status === 'fulfilled' ? window.value.evaluate(() => window.fixture?.diagnostics()) : null));
  await mkdir(output, { recursive: true });
  await writeFile(join(output, 'electron-media-failed.json'), JSON.stringify({ observationMode, error: error.message, diagnostics }, null, 2));
  throw error;
} finally {
  await Promise.allSettled(activeApps.map((app) => app.close()));
  await new Promise((resolve) => server.close(resolve));
}
