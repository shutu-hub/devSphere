import assert from 'node:assert/strict';
import { appendFile, readFile, rename, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { measureHealthyDirectOutput, waitForWeakTurnOutput } from './weak-turn-link.mjs';

const answer = page => page.getByRole('button', { name: '接听', exact: true });
const controls = page => page.getByRole('region', { name: '通话控制', exact: true });

function observeIncomingVisibility(page) {
  return page.evaluate(() => {
    const previous = window.rtcMediaProof.incomingVisibility;
    previous?.observer.disconnect();
    const trace = { at: null, observer: new MutationObserver(() => {
      for (const button of document.querySelectorAll('button')) {
        if (button.textContent?.trim() !== '接听' || button.closest('[aria-hidden="true"], [inert]')) continue;
        const bounds = button.getBoundingClientRect();
        const style = getComputedStyle(button);
        if (bounds.width > 0 && bounds.height > 0 && style.visibility === 'visible') {
          trace.at = Date.now();
          trace.observer.disconnect();
          break;
        }
      }
    }) };
    window.rtcMediaProof.incomingVisibility = trace;
    trace.observer.observe(document.body, {
      subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style', 'aria-hidden', 'hidden', 'inert'],
    });
  });
}

async function closeTrial(pages) {
  for (const page of [...pages].reverse()) {
    const close = controls(page).getByRole('button', { name: /^(离开通话|取消通话)$/ });
    if (await close.isVisible()) {
      await close.click({ timeout: 3500 });
      break;
    }
  }
  await Promise.all(pages.map(async page => {
    await controls(page).waitFor({ state: 'hidden', timeout: 6500 });
    await answer(page).waitFor({ state: 'hidden', timeout: 6500 });
    await page.waitForFunction(() => window.rtcMediaProof.tracks.every(track => track.readyState === 'ended') &&
      !document.querySelector('audio[data-rtc-remote-audio], video[data-rtc-remote-video]'), null, { timeout: 4000 });
  }));
}

async function verifyAuthority(exchange, trial, sample) {
  const name = path.join(exchange, `latency-trial-${trial}`);
  await writeFile(`${name}.pending`, JSON.stringify(sample));
  await rename(`${name}.pending`, `${name}.json`);
  const until = Date.now() + 9000;
  while (Date.now() < until) {
    try {
      return JSON.parse(await readFile(`${name}-authority.json`, 'utf8'));
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
      await delay(50);
    }
  }
  throw new Error('authority acknowledgement timed out');
}

export async function runLatencyTrials(exchange, desktops, links, provider, trialsPerKind, videoOnly) {
  const file = path.join(exchange, 'latency-trials.jsonl');
  const append = row => appendFile(file, `${JSON.stringify(row)}\n`);
  const pages = desktops.map(desktop => desktop.page);
  const [caller, callee] = pages;
  const networkProfile = links ? 'weak-turn-udp' : 'healthy-direct-udp';
  const layout = videoOnly ? 'video_only' : 'alternating_audio_video';
  const planned = trialsPerKind * (videoOnly ? 1 : 2);
  await append({ event: 'campaign-start', trialsPerKind, networkProfile, layout, startedAt: Date.now() });
  let failures = 0;
  const failuresByMedia = { audio: 0, video: 0 };
  const allowedHealthyFailures = trialsPerKind - Math.ceil(trialsPerKind * 0.999);
  for (let trial = 1; trial <= planned; trial++) {
    const mediaKind = !videoOnly && trial % 2 ? 'audio' : 'video';
    const dialName = mediaKind === 'audio' ? '发起语音通话' : '发起视频通话';
    const captureName = mediaKind === 'audio' ? '开启麦克风' : '开启摄像头';
    const anchor = Date.now();
    await append({ event: 'attempt-start', trial, mediaKind, anchor });
    const outcome = { stage: 'prepare', observedRingAt: null, outputs: [null, null], error: null, cleanupError: false };
    let failureSetup;
    let failureMedia;
    try {
      await Promise.all(desktops.map(desktop => desktop.readSetupTrace.reset()));
      assert.equal(await answer(callee).isVisible(), false, 'the previous incoming invitation must be gone');
      if (!links) await observeIncomingVisibility(callee);
      outcome.stage = 'ring';
      const [ring, dial] = await Promise.allSettled([
        answer(callee).waitFor({ state: 'visible', timeout: 6500 }).then(() => Date.now()),
        caller.getByRole('button', { name: dialName, exact: true }).click({ timeout: 6500 }),
      ]);
      if (dial.status !== 'fulfilled') throw new Error('dial failed');
      if (ring.status !== 'fulfilled') throw new Error('ring observation timed out');
      outcome.ringPollAt = ring.value;
      if (!links) {
        outcome.rendererRingAt = await callee.evaluate(() => window.rtcMediaProof.incomingVisibility?.at ?? null);
        if (outcome.rendererRingAt === null || outcome.rendererRingAt > ring.value) {
          throw new Error('no consistent renderer visibility timestamp for the incoming call');
        }
      }
      outcome.observedRingAt = links ? ring.value : outcome.rendererRingAt;
      outcome.stage = 'accept';
      await answer(callee).click({ timeout: 4500 });
      outcome.stage = 'capture';
      const captures = await Promise.allSettled(pages.map(page =>
        page.getByRole('button', { name: captureName, exact: true }).click({ timeout: 7000 })));
      outcome.capture = captures.map(result => result.status === 'fulfilled' ? 'clicked'
        : result.reason?.name === 'TimeoutError' ? 'timeout' : 'not-clicked');
      if (captures.some(result => result.status !== 'fulfilled')) throw new Error('capture controls did not succeed');
      outcome.stage = 'first-output';
      outcome.outputs = await Promise.all(pages.map(async (page, endpoint) => {
        try {
          if (links) {
            const track = await waitForWeakTurnOutput(page, mediaKind, {
              sfuPort: provider.udpPort, turnUrl: `turn:127.0.0.1:${links[endpoint].port}?transport=udp`,
            });
            return { status: 'observed', at: Date.now(), track };
          }
          return await measureHealthyDirectOutput(page, mediaKind, provider.udpPort);
        } catch (error) {
          return { status: error.message === 'unexpected TURN path' ? 'wrong-path' : 'missing-or-timeout' };
        }
      }));
      if (outcome.outputs.some(side => side.status !== 'observed')) throw new Error('actual output was not observed on both endpoints');
      outcome.stage = 'observed';
    } catch (error) {
      outcome.error = { stage: outcome.stage, type: error.name === 'TimeoutError' ? 'timeout' : 'observation-failed' };
      const traces = await Promise.allSettled(desktops.map(desktop => desktop.readSetupTrace.read()));
      failureSetup = traces.map(result => {
        if (result.status !== 'fulfilled') return null;
        const trace = result.value;
        return { http: trace.http.filter(entry => entry.start >= anchor), signal: trace.signal.filter(entry => entry.start >= anchor),
          peers: trace.peers.filter(entry => entry.at >= anchor), ui: trace.ui.filter(entry => entry.at >= anchor),
          capture: trace.capture.filter(entry => entry.at >= anchor) };
      });
      const media = await Promise.allSettled(desktops.map(desktop => desktop.readSetupTrace.mediaState()));
      failureMedia = media.map(result => result.status === 'fulfilled' ? result.value : null);
    }
    try { await closeTrial(pages); }
    catch { outcome.cleanupError = true; }
    const traces = await Promise.allSettled(desktops.map(desktop => desktop.readSetupTrace.read()));
    const command = (endpoint, kind) => {
      const trace = traces[endpoint];
      if (trace.status !== 'fulfilled') return null;
      const attempts = trace.value.http.filter(item => item.kind === kind && item.start >= anchor)
        .sort((left, right) => left.start - right.start);
      if (!attempts.length) return null;
      const first = attempts[0];
      const final = attempts.at(-1);
      // A real 401 → refresh → retry belongs to the same UI command. Preserve its first clock edge.
      return { kind, start: first.start, end: final.end, status: final.status, attempts };
    };
    const dial = command(0, 'start');
    const accept = command(1, 'accept');
    const refresh = traces.map(result => result.status === 'fulfilled'
      ? result.value.http.filter(item => item.kind === 'refresh' && item.start >= anchor) : []);
    const ringMs = dial && outcome.observedRingAt ? outcome.observedRingAt - dial.start : null;
    const rendererRingMs = dial && outcome.rendererRingAt ? outcome.rendererRingAt - dial.start : null;
    const ringPollMs = dial && outcome.ringPollAt ? outcome.ringPollAt - dial.start : null;
    const firstOutputMs = outcome.outputs.map(side => accept && side?.at ? side.at - accept.start : null);
    const ceiling = mediaKind === 'audio' ? (links ? 3000 : 2000) : (links ? 5000 : 3000);
    const slowSetup = firstOutputMs.some(value => value !== null && value > ceiling)
      ? traces.map(result => result.status === 'fulfilled' ? result.value : null)
      : undefined;
    const resources = videoOnly && (trial === 1 || trial % 25 === 0) ? await Promise.all(desktops.map(({ app }) =>
      app.evaluate(({ app }) => app.getAppMetrics().map(metric => ({ pid: metric.pid, type: metric.type,
        workingSetKiB: metric.memory.workingSetSize, peakWorkingSetKiB: metric.memory.peakWorkingSetSize }))))) : undefined;
    const httpOk = stamp => stamp?.status >= 200 && stamp.status < 300;
    const observed = outcome.error === null && !outcome.cleanupError && httpOk(dial) && httpOk(accept) &&
      ringMs >= 0 && ringMs !== null && firstOutputMs.every(value => value !== null && value >= 0);
    const shapingError = provider.hasDirectDelayError();
    const sample = { event: 'trial', trial, mediaKind, anchor, dial, accept, refresh, ringMs, rendererRingMs, ringPollMs, firstOutputMs,
      ...outcome, failureSetup, failureMedia, slowSetup, resources, linkHealth: links?.map(link => link.snapshot()), shapingError,
      status: observed && !shapingError ? 'passed' : 'failed' };
    await append(sample);
    const authority = await verifyAuthority(exchange, trial, sample);
    if (sample.status !== 'passed' || !authority.passed) {
      failures += 1;
      failuresByMedia[mediaKind] += 1;
    }
    console.log(`rtc_latency_trial=${JSON.stringify({ trial, mediaKind, status: sample.status === 'passed' && authority.passed ? 'passed' : 'failed',
      ringMs, rendererRingMs, ringPollMs, firstOutputMs, authority })}`);
    if (outcome.cleanupError || !authority.canContinue) throw new Error('the previous trial failed to release its call resources');
    if (shapingError) throw new Error('the healthy direct fixture could not apply its configured delay');
    if (!links && trialsPerKind >= 1000 && failuresByMedia[mediaKind] > allowedHealthyFailures) {
      await append({ event: 'campaign-stop', reason: 'success-budget-unreachable', completed: trial,
        planned, failuresByMedia, allowedHealthyFailures });
      throw new Error(`healthy direct ${mediaKind} success budget is unreachable after ${trial} completed calls`);
    }
  }
  await append({ event: 'campaign-end', completed: planned, failures });
  await writeFile(path.join(exchange, 'latency-campaign-ended'), 'observed');
}
