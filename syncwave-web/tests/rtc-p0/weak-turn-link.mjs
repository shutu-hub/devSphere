import { createSocket } from 'node:dgram';
import { once } from 'node:events';
import { appendFile } from 'node:fs/promises';
import path from 'node:path';
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';

const loopback = '127.0.0.1';
export const weakTurnProfile = Object.freeze({ rttMs: 150, jitterRangeMs: 30, lossRate: 0.03, bitsPerSecond: 2_000_000 });
const maxBacklogMs = 150;
const maxQueued = 512;
const windowsTimerLeadMs = 16;

function randomSource(seed) {
  let state = seed >>> 0 || 1;
  return () => {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return (state >>> 0) / 0x100000000;
  };
}

function direction(seed, lossRate) {
  const random = randomSource(seed);
  const timers = new Set();
  const delayMs = new Uint32Array(501);
  const counts = { packets: 0, bytes: 0, forwarded: 0, forwardedBytes: 0, randomDrops: 0, overflowDrops: 0,
    burstDrops: 0, routeChangeDrops: 0, maxQueued: 0, maxDelayMs: 0, sendErrors: 0 };
  let nextTransmission = 0;
  let blockedUntil = 0;
  let bitsPerSecond = weakTurnProfile.bitsPerSecond;
  let firstOverflowAt = null;
  return {
    offer(packet, send, isCurrent) {
      const now = performance.now();
      counts.packets += 1;
      counts.bytes += packet.length;
      if (now < blockedUntil) {
        counts.burstDrops += 1;
        return;
      }
      if (random() < lossRate) {
        counts.randomDrops += 1;
        return;
      }
      // Serialize IPv4/UDP bytes at the configured rate before adding independent propagation delay.
      const complete = Math.max(now, nextTransmission) + (packet.length + 28) * 8000 / bitsPerSecond;
      if (complete - now > maxBacklogMs || timers.size >= maxQueued) {
        counts.overflowDrops += 1;
        firstOverflowAt ??= Date.now();
        return;
      }
      nextTransmission = complete;
      const propagation = weakTurnProfile.rttMs / 2 + (random() - 0.5) * weakTurnProfile.jitterRangeMs;
      const due = complete + propagation;
      const task = {};
      const dispatch = () => {
        const dispatched = performance.now();
        if (dispatched < due) {
          task.immediate = setImmediate(dispatch);
          return;
        }
        timers.delete(task);
        if (!isCurrent()) {
          counts.routeChangeDrops += 1;
          return;
        }
        if (dispatched < blockedUntil) {
          counts.burstDrops += 1;
          return;
        }
        send(error => {
          if (error) { counts.sendErrors += 1; return; }
          counts.forwarded += 1;
          counts.forwardedBytes += packet.length;
          const elapsed = dispatched - now;
          delayMs[Math.min(Math.round(elapsed), delayMs.length - 1)] += 1;
          counts.maxDelayMs = Math.max(counts.maxDelayMs, elapsed);
        });
      };
      // Windows may wake a timeout one clock tick late. Wake early and yield until the absolute deadline.
      task.timer = setTimeout(dispatch, Math.max(0, Math.floor(due - now - windowsTimerLeadMs)));
      timers.add(task);
      counts.maxQueued = Math.max(counts.maxQueued, timers.size);
    },
    interrupt(ms) { blockedUntil = performance.now() + ms; },
    setRate(rate) {
      assert.ok(Number.isFinite(rate) && rate > 0);
      bitsPerSecond = rate;
      firstOverflowAt = null;
    },
    snapshot() {
      const quantile = p => {
        const rank = Math.ceil(counts.forwarded * p);
        if (!rank) return null;
        let seen = 0;
        return delayMs.findIndex(count => (seen += count) >= rank);
      };
      return { ...counts, bitsPerSecond, firstOverflowAt, pending: timers.size,
        p50DelayMs: quantile(0.5), p95DelayMs: quantile(0.95), p99DelayMs: quantile(0.99) };
    },
    close() {
      for (const task of timers) {
        clearTimeout(task.timer);
        clearImmediate(task.immediate);
      }
      timers.clear();
    },
  };
}

export async function startWeakTurnLink(t, turnPort, seed, label, flowCapacity = 16, observeMedia, lossRate = weakTurnProfile.lossRate) {
  const frontend = createSocket('udp4');
  const flows = new Map();
  const upload = direction(seed ^ 0x92cbc586, lossRate);
  const download = direction(seed ^ 0x78cf1c3d, lossRate);
  let socketErrors = 0;
  let flowLimitDrops = 0;
  const stunTransactions = new Map();
  const stunTrace = [];
  function observeStun(packet, direction) {
    if (stunTrace.length >= 160 || packet.length < 20 || (packet[0] & 0xc0) !== 0 || packet.readUInt32BE(4) !== 0x2112a442) return null;
    const key = packet.subarray(8, 20).toString('hex');
    if (!stunTransactions.has(key)) stunTransactions.set(key, stunTransactions.size + 1);
    const entry = { type: packet.readUInt16BE(0), transaction: stunTransactions.get(key), direction, arrival: Date.now() };
    stunTrace.push(entry);
    return entry;
  }
  frontend.on('error', () => { socketErrors += 1; });
  function createFlow(port) {
    const backend = createSocket('udp4');
    const flow = { socket: backend, lastSeen: performance.now() };
    backend.on('error', () => { socketErrors += 1; });
    backend.on('message', (reply, sender) => {
      if (sender.address === loopback && sender.port === turnPort && flows.get(port) === flow) {
        flow.lastSeen = performance.now();
        observeMedia?.('download', reply, 'offered');
        const trace = observeStun(reply, 'download');
        download.offer(reply, done => {
          if (trace) trace.send = Date.now();
          observeMedia?.('download', reply, 'delivered');
          frontend.send(reply, port, loopback, done);
        }, () => flows.get(port) === flow);
      }
    });
    return flow;
  }
  frontend.on('message', (packet, source) => {
    if (source.address !== loopback) return;
    const now = performance.now();
    let flow = flows.get(source.port);
    if (!flow) {
      // Repeated calls open new UDP sockets. Keep recent flows long enough for normal TURN teardown.
      for (const [port, stored] of flows) {
        if (now - stored.lastSeen > 30_000) {
          flows.delete(port);
          stored.socket.close();
        }
      }
      if (flows.size >= flowCapacity) { flowLimitDrops += 1; return; }
      flow = createFlow(source.port);
      flow.socket.bind(0, loopback);
      flows.set(source.port, flow);
    }
    flow.lastSeen = now;
    observeMedia?.('upload', packet, 'offered');
    const trace = observeStun(packet, 'upload');
    upload.offer(packet, done => {
      if (trace) trace.send = Date.now();
      observeMedia?.('upload', packet, 'delivered');
      flow.socket.send(packet, turnPort, loopback, done);
    }, () => flows.get(source.port) === flow);
  });
  const listening = once(frontend, 'listening');
  frontend.bind(0, loopback);
  await listening;
  const snapshot = () => ({ label, seed, lossRate, flows: flows.size, socketErrors, flowLimitDrops, upload: upload.snapshot(), download: download.snapshot() });
  async function rebind() {
    const previous = [...flows];
    assert.ok(previous.length > 0, 'the TURN link must have real flows before rebinding');
    const replacements = previous.map(([port, old]) => ({ port, old, next: createFlow(port) }));
    const bound = await Promise.allSettled(replacements.map(({ next }) => {
      const listening = once(next.socket, 'listening');
      next.socket.bind(0, loopback);
      return listening;
    }));
    if (bound.some(result => result.status === 'rejected') || flows.size !== previous.length ||
      replacements.some(({ port, old }) => flows.get(port) !== old)) {
      for (let index = 0; index < replacements.length; index++) {
        if (bound[index].status === 'fulfilled') replacements[index].next.socket.close();
      }
      throw new Error('could not safely replace the current TURN proxy flows');
    }
    const changed = replacements.map(({ old, next }) => ({ fromPort: old.socket.address().port, toPort: next.socket.address().port }));
    const startedAt = performance.now();
    for (const { port, old, next } of replacements) {
      flows.set(port, next);
      old.socket.close();
    }
    return { utc: new Date().toISOString(), startedAt, changed };
  }
  t.after(() => {
    console.log(`rtc_weak_turn_link=${JSON.stringify(snapshot())}`);
    upload.close();
    download.close();
    return Promise.all([frontend, ...[...flows.values()].map(flow => flow.socket)]
      .map(socket => new Promise(resolve => socket.close(resolve))));
  });
  return { port: frontend.address().port, snapshot, wireTrace: () => stunTrace, rebind,
    interruptDownload(ms) { download.interrupt(ms); },
    setDownloadRate(rate) { download.setRate(rate); } };
}

async function sampleMedia(page, kind) {
  return page.evaluate(async media => {
    const selector = media === 'audio' ? 'audio[data-rtc-remote-audio]' : 'video[data-rtc-remote-video]';
    const playing = [...document.querySelectorAll(selector)].find(element => !element.paused && element.currentTime > 0);
    for (const peer of [...window.rtcMediaProof.connections].reverse()) {
      if (peer.connectionState !== 'connected') continue;
      const stats = await peer.getStats();
      for (const track of stats.values()) {
        if (track.type !== 'inbound-rtp' || track.kind !== media || !track.packetsReceived) continue;
        const transport = stats.get(track.transportId);
        const pair = stats.get(transport?.selectedCandidatePairId);
        const local = stats.get(pair?.localCandidateId);
        const remote = stats.get(pair?.remoteCandidateId);
        return {
          id: track.id, packets: track.packetsReceived, lost: track.packetsLost,
          samples: track.totalSamplesReceived ?? null, energy: track.totalAudioEnergy ?? null,
          concealedSamples: track.concealedSamples ?? null, concealmentEvents: track.concealmentEvents ?? null,
          frames: track.framesDecoded ?? null, framesDropped: track.framesDropped ?? null,
          freezeMs: track.totalFreezesDuration == null ? null : track.totalFreezesDuration * 1000,
          width: track.frameWidth ?? null, height: track.frameHeight ?? null,
          rendered: Boolean(playing && (media === 'audio' || (playing.videoWidth > 0 && playing.videoHeight > 0))),
          playback: playing?.currentTime ?? null, rttMs: pair?.currentRoundTripTime == null ? null : pair.currentRoundTripTime * 1000,
          localType: local?.candidateType, localProtocol: local?.protocol, relayProtocol: local?.relayProtocol, url: local?.url ?? null,
          remoteType: remote?.candidateType, remotePort: remote?.port, remoteProtocol: remote?.protocol,
        };
      }
    }
    return null;
  }, kind);
}

export async function weakTurnObservation(exchange, metric) {
  await appendFile(path.join(exchange, 'weak-turn-observations.jsonl'), `${JSON.stringify(metric)}\n`);
}

export async function waitForWeakTurnOutput(page, kind, expected) {
  const until = performance.now() + 12000;
  do {
    const track = await sampleMedia(page, kind);
    if (track?.rendered && track.playback >= (kind === 'audio' ? 0.15 : 0.1) &&
      (kind === 'audio' ? track.samples > 0 && track.energy > 0 : track.frames > 2)) {
      if (expected && (track.localType !== 'relay' || track.relayProtocol !== 'udp' || track.remoteProtocol !== 'udp' ||
        track.remotePort !== expected.sfuPort || track.url !== expected.turnUrl)) throw new Error('unexpected TURN path');
      return track;
    }
    await delay(60);
  } while (performance.now() < until);
  assert.fail(`no ${kind} RTP-backed playback in 12 seconds`);
}

export async function measureHealthyDirectOutput(page, kind, sfuPort) {
  const first = await waitForWeakTurnOutput(page, kind);
  const at = Date.now();
  const until = performance.now() + 4500;
  let sample = first;
  do {
    if (sample?.localType && sample?.remoteType) {
      if (sample.id !== first.id || !['host', 'prflx'].includes(sample.localType) ||
        !['host', 'prflx'].includes(sample.remoteType) || sample.localProtocol !== 'udp' ||
        sample.remoteProtocol !== 'udp' || sample.remotePort !== sfuPort) return { status: 'wrong-path', at, track: first, path: sample };
      if (sample.rttMs !== null) {
        const status = sample.rttMs >= 30 && sample.rttMs <= 50 ? 'observed' : 'rtt-outside-profile';
        return { status, at, track: first, pathRttMs: sample.rttMs };
      }
    }
    await delay(80);
    sample = await sampleMedia(page, kind);
  } while (performance.now() < until);
  return { status: 'rtt-unverified', at, track: first };
}

export async function observeWeakTurnMedia(exchange, pages, links, sfuPort, kind, firstReadyMs) {
  const windowMs = 5000;
  const started = performance.now();
  const samples = [];
  const beforeLinks = links.map(link => link.snapshot());
  for (;;) {
    const tracks = await Promise.all(pages.map(page => sampleMedia(page, kind)));
    samples.push({ elapsedMs: Math.round(performance.now() - started), tracks });
    if (performance.now() - started >= windowMs) break;
    await delay(250);
  }
  const last = samples.at(-1);
  const afterLinks = links.map(link => link.snapshot());
  const expectedUrls = links.map(link => `turn:${loopback}:${link.port}?transport=udp`);
  const outcomes = pages.map((_, endpoint) => {
    let gapMs = 0;
    let lastAdvance = samples[0];
    let lastCount = -1;
    for (const sample of samples) {
      const track = sample.tracks[endpoint];
      const count = kind === 'audio' ? track?.packets : track?.frames;
      gapMs = Math.max(gapMs, sample.elapsedMs - lastAdvance.elapsedMs);
      if (count != null && count > lastCount) {
        lastCount = count;
        lastAdvance = sample;
      }
    }
    const start = samples[0].tracks[endpoint];
    const end = last.tracks[endpoint];
    const linkActive = ['upload', 'download'].every(direction =>
      afterLinks[endpoint][direction].forwarded > beforeLinks[endpoint][direction].forwarded);
    return {
      progressed: Boolean(start && end && end.id === start.id && end.packets > start.packets &&
        end.playback > start.playback && (kind === 'audio' ? end.samples > start.samples && end.energy > start.energy : end.frames > start.frames)),
      pathVerified: linkActive && samples.every(sample => {
        const track = sample.tracks[endpoint];
        return track?.localType === 'relay' && track.relayProtocol === 'udp' && track.remotePort === sfuPort &&
          track.remoteProtocol === 'udp' && (track.url === null || track.url === expectedUrls[endpoint]);
      }),
      maxObservedGapMs: gapMs,
    };
  });
  await weakTurnObservation(exchange, { kind, firstReadyMs, sfuPort, expectedUrls, samples, beforeLinks, afterLinks, outcomes });
  assert.ok(outcomes.every(side => side.progressed && side.pathVerified), `${kind} must progress on both restricted TURN routes`);
  console.log(`rtc_weak_turn_media=${JSON.stringify({ kind, firstReadyMs, elapsedMs: last.elapsedMs, outcomes })}`);
}

export async function verifyWeakTurnBurst(exchange, receiver, link) {
  const before = await Promise.all(['audio', 'video'].map(kind => sampleMedia(receiver, kind)));
  assert.ok(before.every(track => track?.playback > 0), 'the impaired endpoint must start with live audio and video');
  const beforeLink = link.snapshot();
  const burstMs = 600;
  const started = performance.now();
  link.interruptDownload(burstMs);
  await delay(burstMs + 150);
  const quiet = await Promise.all(['audio', 'video'].map(kind => sampleMedia(receiver, kind)));
  let recovered = false;
  let after;
  while (performance.now() - started < 12000) {
    after = await Promise.all(['audio', 'video'].map(kind => sampleMedia(receiver, kind)));
    recovered = after.every((track, index) => track?.id === before[index].id && track?.packets > (quiet[index]?.packets ?? before[index].packets)) &&
      after[0].energy > (quiet[0]?.energy ?? before[0].energy) && after[1].frames > (quiet[1]?.frames ?? before[1].frames);
    if (recovered) break;
    await delay(75);
  }
  const afterLink = link.snapshot();
  const record = { kind: 'burst', burstMs, recovered, recoveryUpperMs: Math.ceil(performance.now() - started), before, quiet, after, beforeLink, afterLink };
  await weakTurnObservation(exchange, record);
  console.log(`rtc_weak_turn_burst=${JSON.stringify({ recovered, burstMs, recoveryUpperMs: record.recoveryUpperMs,
    drops: afterLink.download.burstDrops - beforeLink.download.burstDrops })}`);
  assert.ok(recovered && afterLink.download.burstDrops > beforeLink.download.burstDrops, 'both media must recover after actual downstream drops');
}

export async function verifyWeakTurnNatRebind(exchange, pages, links, relay, sfuPort, index) {
  const sample = () => Promise.all(pages.map(page => Promise.all(['audio', 'video'].map(kind => sampleMedia(page, kind)))));
  const matchesRoute = (track, endpoint) => track?.rendered && track.localType === 'relay' && track.relayProtocol === 'udp' &&
    track.remoteProtocol === 'udp' && track.remotePort === sfuPort && track.url === `turn:${loopback}:${links[endpoint].port}?transport=udp`;
  const before = await sample();
  assert.ok(before.every((tracks, endpoint) => tracks.every(track => matchesRoute(track, endpoint))),
    'both endpoints must be using the verified TURN path before switching');
  const allocationsBefore = await relay.allocations();
  const mapping = await links[index].rebind();
  assert.ok(mapping.changed.every(change => change.fromPort !== change.toPort));
  const trace = [];
  let recovered = false;
  while (performance.now() - mapping.startedAt <= 12000) {
    const tracks = await sample();
    const allocations = await relay.allocations();
    const elapsedMs = Math.ceil(performance.now() - mapping.startedAt);
    trace.push({ elapsedMs, allocations, tracks });
    recovered = elapsedMs <= 12000 && allocations > allocationsBefore && tracks.every((values, endpoint) => values.every((track, kind) => {
      if (!matchesRoute(track, endpoint)) return false;
      const prior = before[endpoint][kind];
      const sameStream = track.id === prior.id;
      return track.packets > (sameStream ? prior.packets : 0) &&
        track.playback > (sameStream ? prior.playback : 0.15) &&
        (kind === 0 ? track.energy > (sameStream ? prior.energy : 0) : track.frames > (sameStream ? prior.frames : 2));
    }));
    if (recovered) break;
    await delay(110);
  }
  const elapsedMs = Math.ceil(performance.now() - mapping.startedAt);
  await weakTurnObservation(exchange, { kind: 'nat-rebind', endpoint: index, mapping, allocationsBefore, before,
    recovered, elapsedMs, trace, links: links.map(link => link.snapshot()) });
  console.log(`rtc_weak_turn_nat_rebind=${JSON.stringify({ endpoint: index, recovered, elapsedMs, allocationsBefore,
    allocationsAfter: trace.at(-1)?.allocations })}`);
  assert.ok(recovered, 'existing call must recover verified bidirectional media within the network recovery budget');
}
