import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { createInterface } from 'node:readline';
import { chromium } from 'playwright';

const [executablePath, peerExecutable, ...options] = process.argv.slice(2);
assert.ok(executablePath && peerExecutable, 'expected Chromium and fixture executable paths');
const bridge = options.includes('--bridge');
const firOptions = options.filter(option => option.startsWith('--fir-subscriber='));
const firSubscriber = firOptions[0]?.slice('--fir-subscriber='.length);
const twccOptions = options.filter(option => option === '--twcc' || option === '--twcc-default');
assert.ok(twccOptions.length <= 1 && (!twccOptions.length || bridge), 'feedback mode requires one bridge option');
const checkTwcc = twccOptions[0] === '--twcc';
const loss = options.includes('--loss');
const burst = options.includes('--burst');
const startupLoss = options.includes('--startup-loss');
const weakOptions = options.filter(option => option.startsWith('--weak-subscriber='));
const weakSeedInput = weakOptions[0]?.match(/^--weak-subscriber=(\d+)$/)?.[1];
const weakSeed = weakOptions.length ? Number(weakSeedInput) : null;
const h264Options = options.filter(option => option.startsWith('--h264='));
const h264SendOptions = options.filter(option => option.startsWith('--h264-send='));
const texture = options.includes('--h264-texture');
const webCodecsSource = options.includes('--h264-webcodecs-source');
const lowerSendLevel = options.includes('--h264-allow-lower-send-level');
assert.ok(h264Options.length <= 1, 'choose one H.264 profile per case');
const h264 = h264Options[0]?.match(/^--h264=([\da-f]{6})\/([01])$/i);
assert.ok(h264Options.length === 0 || h264, 'expected --h264=profile-level-id/packetization-mode');
const h264Send = h264SendOptions[0]?.match(/^--h264-send=([\da-f]{6})\/([01])$/i);
assert.ok(h264SendOptions.length === 0 || (h264SendOptions.length === 1 && h264 && h264Send && bridge &&
  h264Send[1].slice(0, 4).toLowerCase() === h264[1].slice(0, 4).toLowerCase() && h264Send[2] === h264[2]),
'--h264-send requires a bridge and the same H.264 profile and mode');
assert.ok(!texture || h264?.[2] === '1', 'H.264 texture case requires packetization mode 1');
assert.ok(!webCodecsSource || (bridge && h264?.[1] === '4d001f' && !(loss || burst || startupLoss)),
  'WebCodecs source validates H.264 Main bitstream transfer in bridge mode');
assert.ok(!lowerSendLevel || (h264Send && Number.parseInt(h264Send[1], 16) > Number.parseInt(h264[1], 16)),
  'lower-level check requires a higher requested publisher level');
const videoFormat = h264 ? {
  mime: 'video/h264', profile: h264[1].toLowerCase(), mode: h264[2],
  senderProfile: h264Send?.[1].toLowerCase() ?? h264[1].toLowerCase(), texture, lowerSendLevel, webCodecsSource,
} : { mime: 'video/vp8' };
const impairments = [loss, burst, startupLoss].filter(Boolean).length;
assert.ok(bridge || impairments === 0, 'loss modes require --bridge');
assert.ok(impairments <= 1, 'choose one loss mode per test');
assert.ok(!weakOptions.length || (weakOptions.length === 1 && Number.isSafeInteger(weakSeed) && weakSeed >= 0 && bridge &&
  !h264 && !impairments && !twccOptions.length && !firSubscriber), 'weak network requires a standalone VP8 bridge scenario and a seed');
assert.ok(!firOptions.length || (firOptions.length === 1 && firSubscriber && bridge && !h264 && !impairments && !twccOptions.length),
  'FIR subscriber requires a bridge with a single independent VP8 subscriber');
const engines = options.filter(option => ![
  '--bridge', '--loss', '--burst', '--startup-loss', '--h264-texture', '--h264-allow-lower-send-level', '--h264-webcodecs-source',
  ...h264Options, ...h264SendOptions,
  ...weakOptions,
  ...twccOptions,
  ...firOptions,
].includes(option));
const candidates = engines.length ? engines : ['str0m', 'rtc'];
assert.ok(candidates.every(name => ['str0m', 'rtc'].includes(name)), 'unknown fixture candidate');
const turnUrl = process.env.SYNCWAVE_R0_TURN_URL;
const turnAddress = turnUrl ? new URL(turnUrl) : null;
const tlsRelay = turnAddress?.protocol === 'turns:';
const tlsEndpoint = tlsRelay ? new URL(`https://${turnAddress.pathname}`) : null;
const relayTransport = tlsRelay ? 'tls' : turnAddress?.searchParams.get('transport') ?? null;
const expectTlsRejection = process.env.SYNCWAVE_R0_TURN_EXPECT_REJECTION === 'true';
const turnProfileRoot = process.env.SYNCWAVE_R0_TURN_PROFILE_ROOT;
assert.ok(!expectTlsRejection || (tlsRelay && bridge && !firSubscriber), 'TLS rejection requires the two-browser TURN/TLS fixture');
assert.ok(!turnProfileRoot || (tlsRelay && bridge && !expectTlsRejection && !firSubscriber),
  'profile trust requires the local TURN/TLS positive fixture');
const iceConfig = turnUrl ? {
  iceTransportPolicy: 'relay',
  iceServers: [{
    urls: turnUrl,
    username: process.env.SYNCWAVE_R0_TURN_USERNAME,
    credential: process.env.SYNCWAVE_R0_TURN_PASSWORD,
  }],
} : {};

async function openPage(page, direction) {
  await page.evaluate(async ({ config, direction, videoFormat }) => {
    const audio = new AudioContext({ sampleRate: 48000 });
    let tracks = [];
    let frameTimer;
    let encodedVideo;
    let videoWorker;
    let videoSourceError;
    if (direction !== 'recvonly') {
      const source = audio.createOscillator();
      source.frequency.value = 440;
      const gain = audio.createGain();
      gain.gain.value = 0.15;
      const stream = audio.createMediaStreamDestination();
      source.connect(gain).connect(stream);
      source.start();
      const canvas = document.createElement('canvas');
      canvas.width = 320;
      canvas.height = 180;
      const context = canvas.getContext('2d');
      const pattern = videoFormat.texture ? context.createImageData(320, 180) : null;
      if (pattern) {
        let seed = 82313;
        for (let offset = 0; offset < pattern.data.length; offset += 4) {
          seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
          pattern.data.set([seed & 255, seed >>> 8 & 255, seed >>> 16 & 255, 255], offset);
        }
      }
      let index = 0;
      const draw = () => {
        if (pattern) context.putImageData(pattern, 0, 0);
        else {
          context.fillStyle = '#19304a';
          context.fillRect(0, 0, 320, 180);
        }
        context.fillStyle = '#f99b32';
        context.fillRect(index++ * 8 % 260, 55, 60, 70);
      };
      draw();
      frameTimer = setInterval(draw, 40);
      tracks = [...stream.stream.getAudioTracks(), ...canvas.captureStream(25).getVideoTracks()];
      if (videoFormat.webCodecsSource) {
        const configuration = {
          codec: `avc1.${videoFormat.senderProfile}`, width: 320, height: 180, framerate: 25,
          bitrate: 600000, avc: { format: 'annexb' }, hardwareAcceleration: 'prefer-hardware',
        };
        if (!(await VideoEncoder.isConfigSupported(configuration)).supported) throw new Error('H.264 Main WebCodecs source unavailable');
        encodedVideo = [];
        const encoder = new VideoEncoder({
          output(chunk) {
            const bytes = new ArrayBuffer(chunk.byteLength);
            chunk.copyTo(bytes);
            encodedVideo.push(bytes);
          },
          error(error) { videoSourceError = error.message; },
        });
        try {
          encoder.configure(configuration);
          for (let frame = 0; frame < 24; frame++) {
            draw();
            const pixels = new VideoFrame(canvas, { timestamp: frame * 40000 });
            encoder.encode(pixels, { keyFrame: true });
            pixels.close();
          }
          await encoder.flush();
          if (videoSourceError || encodedVideo.length !== 24) throw new Error(videoSourceError ?? 'missing WebCodecs frames');
        } finally {
          if (encoder.state !== 'closed') encoder.close();
        }
      }
    }
    await audio.resume();

    const peer = new RTCPeerConnection(config);
    const stateChanges = [];
    const iceErrors = [];
    peer.addEventListener('icecandidateerror', event => {
      iceErrors.push({ code: event.errorCode, text: event.errorText });
    });
    for (const event of ['iceconnectionstatechange', 'connectionstatechange']) {
      peer.addEventListener(event, () => {
        stateChanges.push({ ms: Math.round(performance.now()), ice: peer.iceConnectionState, connection: peer.connectionState });
      });
    }
    for (const track of direction === 'recvonly' ? ['audio', 'video'] : tracks) {
      const kind = typeof track === 'string' ? track : track.kind;
      const codec = kind === 'audio' ? 'audio/opus' : videoFormat.mime;
      const transceiver = peer.addTransceiver(track, { direction });
      const endpoint = direction === 'sendonly' ? RTCRtpSender : RTCRtpReceiver;
      const capabilities = endpoint.getCapabilities(kind).codecs;
      const selected = capabilities.filter(entry => {
        if (entry.mimeType.toLowerCase() !== codec) return false;
        if (codec !== 'video/h264') return true;
        const params = Object.fromEntries(entry.sdpFmtpLine.toLowerCase().split(';').map(field => field.trim().split('=')));
        const profile = direction === 'sendonly' ? videoFormat.senderProfile : videoFormat.profile;
        return params['profile-level-id'] === profile && params['packetization-mode'] === videoFormat.mode;
      });
      if (!selected.length) throw new Error(`codec unavailable on ${direction}: ${codec} ${videoFormat.profile ?? ''}/${videoFormat.mode ?? ''}`);
      if (kind === 'video') {
        selected.push(...capabilities.filter(entry => entry.mimeType.toLowerCase() === 'video/rtx'));
      }
      transceiver.setCodecPreferences(selected);
      if (kind === 'video' && encodedVideo) {
        const source = URL.createObjectURL(new Blob([`
          self.onrtctransform = ({ transformer }) => {
            let index = 0;
            const { frames } = transformer.options;
            transformer.readable.pipeThrough(new TransformStream({
              transform(frame, output) {
                frame.data = frames[index++ % frames.length].slice(0);
                output.enqueue(frame);
              },
            })).pipeTo(transformer.writable).catch(error => self.postMessage(error.message));
          };
        `], { type: 'text/javascript' }));
        videoWorker = new Worker(source);
        URL.revokeObjectURL(source);
        videoWorker.onmessage = ({ data }) => { videoSourceError = data; };
        videoWorker.onerror = error => { videoSourceError = error.message; };
        transceiver.sender.transform = new RTCRtpScriptTransform(videoWorker, { frames: encodedVideo });
      }
    }

    const video = document.createElement('video');
    video.autoplay = true;
    video.muted = true;
    video.playsInline = true;
    const playback = document.createElement('audio');
    playback.autoplay = true;
    playback.volume = 0;
    document.body.append(video, playback);
    let presented = 0;
    let presentationCallbacks = 0;
    const nextFrame = (_now, metadata) => {
      presentationCallbacks++;
      presented = metadata.presentedFrames;
      video.requestVideoFrameCallback(nextFrame);
    };
    video.requestVideoFrameCallback(nextFrame);
    const analyser = audio.createAnalyser();
    analyser.fftSize = 4096;
    const silence = audio.createGain();
    silence.gain.value = 0;
    analyser.connect(silence).connect(audio.destination);
    const frequencies = new Float32Array(analyser.frequencyBinCount);
    let audioError = null;
    peer.ontrack = ({ track }) => {
      const remote = new MediaStream([track]);
      if (track.kind === 'audio') {
        playback.srcObject = remote;
        audio.createMediaStreamSource(remote).connect(analyser);
        void playback.play().catch(error => { audioError = error.name; });
      } else {
        video.srcObject = remote;
      }
    };

    globalThis.syncwave = {
      async offer(restart) {
        if (restart) peer.restartIce();
        await peer.setLocalDescription(await peer.createOffer());
        const deadline = performance.now() + 6000;
        while (peer.iceGatheringState !== 'complete' && performance.now() < deadline) {
          await new Promise(resolve => setTimeout(resolve, 25));
        }
        if (peer.iceGatheringState !== 'complete') throw new Error('ICE gathering timed out');
        return peer.localDescription.sdp;
      },
      async answer(sdp) {
        await peer.setRemoteDescription({ type: 'answer', sdp });
      },
      async stats() {
        const report = await peer.getStats();
        const entries = [...report.values()];
        const inbound = kind => entries.find(entry => entry.type === 'inbound-rtp' && entry.kind === kind);
        const outbound = kind => entries.find(entry => entry.type === 'outbound-rtp' && entry.kind === kind);
        const voice = inbound('audio');
        const picture = inbound('video');
        const codec = entry => report.get(entry?.codecId)?.mimeType.toLowerCase() ?? null;
        const transport = entries.find(entry => entry.type === 'transport' && entry.selectedCandidatePairId);
        const pair = report.get(transport?.selectedCandidatePairId);
        const local = report.get(pair?.localCandidateId);
        const remote = report.get(pair?.remoteCandidateId);
        analyser.getFloatFrequencyData(frequencies);
        const toneBin = Math.round(440 * analyser.fftSize / audio.sampleRate);
        return {
          ice: peer.iceConnectionState,
          connection: peer.connectionState,
          dtls: transport?.dtlsState ?? null,
          srtpCipher: transport?.srtpCipher ?? null,
          iceLocalUfrag: transport?.iceLocalUsernameFragment ?? null,
          pairState: pair?.state ?? null,
          pairId: pair?.id ?? null,
          pairResponses: pair?.responsesReceived ?? 0,
          pairRoundTripMs: pair?.currentRoundTripTime === undefined ? null : Math.round(pair.currentRoundTripTime * 1000),
          localType: local?.candidateType ?? null,
          remoteType: remote?.candidateType ?? null,
          relayProtocol: local?.relayProtocol ?? null,
          protocol: remote?.protocol ?? null,
          audioCodec: codec(voice),
          videoCodec: codec(picture),
          videoFmtp: report.get(picture?.codecId)?.sdpFmtpLine ?? null,
          samples: voice?.totalSamplesReceived ?? 0,
          concealed: voice?.concealedSamples ?? 0,
          audioPackets: voice?.packetsReceived ?? 0,
          videoPackets: picture?.packetsReceived ?? 0,
          videoNacks: picture?.nackCount ?? 0,
          videoPlis: picture?.pliCount ?? 0,
          videoRepairs: picture?.retransmittedPacketsReceived ?? 0,
          videoKeyFrames: picture?.keyFramesDecoded ?? 0,
          audioPlaying: !playback.paused && playback.currentTime > 0,
          audioError,
          toneDb: Number.isFinite(frequencies[toneBin]) ? frequencies[toneBin] : null,
          decoded: picture?.framesDecoded ?? 0,
          presented,
          presentationCallbacks,
          playbackDroppedFrames: video.getVideoPlaybackQuality().droppedVideoFrames,
          width: video.videoWidth,
          height: video.videoHeight,
          directions: peer.getTransceivers().map(transceiver => transceiver.currentDirection),
          audioSent: outbound('audio')?.packetsSent ?? 0,
          videoSent: outbound('video')?.packetsSent ?? 0,
          audioSender: outbound('audio')?.ssrc ?? null,
          videoSender: outbound('video')?.ssrc ?? null,
          videoSenderCodec: codec(outbound('video')),
          videoSenderFmtp: report.get(outbound('video')?.codecId)?.sdpFmtpLine ?? null,
          videoPlisReceived: outbound('video')?.pliCount ?? 0,
          videoFirsReceived: outbound('video')?.firCount ?? 0,
          videoKeyFramesSent: outbound('video')?.keyFramesEncoded ?? 0,
          videoSourceError: videoSourceError ?? null,
          stateChanges: stateChanges.slice(-12),
          iceErrors: iceErrors.slice(-12),
        };
      },
      async stopSending() {
        await Promise.all(peer.getSenders().map(sender => sender.replaceTrack(null)));
        if (videoWorker) {
          peer.getSenders().forEach(sender => { if (sender.transform) sender.transform = null; });
          videoWorker.terminate();
          videoWorker = undefined;
        }
        tracks.forEach(track => track.stop());
        clearInterval(frameTimer);
      },
      async close() {
        peer.close();
        clearInterval(frameTimer);
        tracks.forEach(track => track.stop());
        await audio.close();
        videoWorker?.terminate();
      },
    };
  }, { config: iceConfig, direction, videoFormat });
}

const ufrag = sdp => {
  const found = sdp.match(/^a=ice-ufrag:([^\r\n]+)/m)?.[1];
  assert.ok(found, 'missing ICE username fragment');
  return found;
};

const stats = page => page.evaluate(() => globalThis.syncwave.stats());
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const publicStats = ({ iceLocalUfrag, ...rest }) => {
  void iceLocalUfrag;
  return rest;
};

function videoBinding(sdp) {
  const video = sdp.split(/\r?\n(?=m=)/).find(section => section.startsWith('m=video '));
  const codec = videoFormat.mime.split('/')[1];
  const primary = video?.match(new RegExp(`^a=rtpmap:(\\d+) ${codec}/90000\\r?$`, 'mi'))?.[1];
  assert.ok(primary, `missing ${codec} payload binding`);
  const rtx = [...video.matchAll(/^a=rtpmap:(\d+) rtx\/90000\r?$/gmi)].find(([, pt]) =>
    video.split(/\r?\n/).includes(`a=fmtp:${pt} apt=${primary}`))?.[1];
  const fmtp = video.match(new RegExp(`^a=fmtp:${primary} ([^\\r\\n]+)`, 'mi'))?.[1] ?? null;
  return { primary: Number(primary), rtx: rtx ? Number(rtx) : null, fmtp };
}

function matchesVideoFmtp(fmtp, profile = videoFormat.profile) {
  if (!h264) return true;
  const params = Object.fromEntries((fmtp ?? '').toLowerCase().split(';').map(field => field.trim().split('=')));
  return params['profile-level-id'] === profile && (params['packetization-mode'] ?? '0') === videoFormat.mode;
}

const matchesSenderFmtp = fmtp => matchesVideoFmtp(fmtp, videoFormat.senderProfile) ||
  (lowerSendLevel && matchesVideoFmtp(fmtp));

function routeMatches(stats, expectedUfrag) {
  const expectedRoute = turnUrl
    ? stats.localType === 'relay' && stats.relayProtocol === relayTransport
    : ['host', 'prflx'].includes(stats.localType) && stats.relayProtocol === null;
  return stats.dtls === 'connected' && stats.srtpCipher &&
    stats.iceLocalUfrag === expectedUfrag && stats.protocol === 'udp' && expectedRoute;
}

const connected = (stats, expectedUfrag) => routeMatches(stats, expectedUfrag) && stats.pairState === 'succeeded';

function sameActiveTransport(stats, expectedUfrag, previousPair) {
  // Chromium may mark the nominated pair in-progress while a new check is pending.
  return stats.connection === 'connected' && ['connected', 'completed'].includes(stats.ice) &&
    ['succeeded', 'in-progress'].includes(stats.pairState) && stats.pairId === previousPair.pairId &&
    routeMatches(stats, expectedUfrag);
}

async function observe(page, expectedUfrag, previousPair, transportOnly = false) {
  const waitStarted = performance.now();
  let baseline = previousPair ? null : { samples: 0, concealed: 0, decoded: 0, presented: 0 };
  let last;
  while (performance.now() - waitStarted < 12000) {
    last = await stats(page);
    if (connected(last, expectedUfrag) &&
        (!previousPair || last.pairId !== previousPair.pairId || last.pairResponses > previousPair.pairResponses)) {
      if (transportOnly) return publicStats(last);
      baseline ??= last;
      const decodedSamplesDelta = last.samples - baseline.samples - (last.concealed - baseline.concealed);
      const decodedFramesDelta = last.decoded - baseline.decoded;
      const presentedFramesDelta = last.presented - baseline.presented;
      if (last.audioCodec === 'audio/opus' && last.videoCodec === videoFormat.mime && matchesVideoFmtp(last.videoFmtp) &&
          last.audioPlaying && last.toneDb !== null && last.toneDb > -65 && decodedSamplesDelta >= 24000 &&
          decodedFramesDelta >= 12 && presentedFramesDelta >= 8 && last.width === 320 && last.height === 180) {
        return { ...publicStats(last), decodedSamplesDelta, decodedFramesDelta, presentedFramesDelta,
          observationMs: Math.round(performance.now() - waitStarted) };
      }
    }
    await pause(100);
  }
  throw new Error(`missing DTLS/SRTP, selected UDP or decoded media progress: ${JSON.stringify(publicStats(last))}`);
}

async function observeNetworkWindows(viewer, path, previous, count, windows) {
  let before = await stats(viewer);
  let sampledAt = performance.now();
  for (let second = 0; second < count; second++) {
    await pause(1000);
    const after = await stats(viewer);
    const now = performance.now();
    const window = {
      elapsedMs: Math.round(now - sampledAt),
      validAudioSamples: after.samples - before.samples - (after.concealed - before.concealed),
      concealedAudioSamples: after.concealed - before.concealed,
      decodedFrames: after.decoded - before.decoded,
      presentedFrames: after.presented - before.presented,
      presentationCallbacks: after.presentationCallbacks - before.presentationCallbacks,
      playbackDroppedFrames: after.playbackDroppedFrames - before.playbackDroppedFrames,
      pairRoundTripMs: after.pairRoundTripMs,
      freshPairResponses: after.pairResponses - before.pairResponses,
      width: after.width, height: after.height,
    };
    windows.push(window);
    assert.ok(sameActiveTransport(after, path.local, previous), 'subscriber transport changed during network profile');
    assert.ok(after.audioPlaying && Number.isFinite(after.toneDb) && after.toneDb > -65 && window.validAudioSamples >= 24000 &&
      window.decodedFrames >= 6 && window.presentedFrames >= 6 && after.width === 320 && after.height === 180,
    `decoded media did not progress throughout the interval: ${JSON.stringify(window)}`);
    before = after;
    sampledAt = now;
  }
}

async function verifyWeakSubscriber(viewer, publisher, command, result, start, publishing) {
  const before = await stats(publisher);
  const trace = { seed: weakSeed, healthy: [], impaired: [], recovered: [] };
  result.weakSubscriber = trace;
  await observeNetworkWindows(viewer, start, result.initial, 3, trace.healthy);
  await command({ type: 'impair_subscriber', seed: weakSeed }, 'subscriber_impaired');
  await pause(350);
  await observeNetworkWindows(viewer, start, result.initial, 8, trace.impaired);
  trace.active = (await command({ type: 'snapshot' }, 'snapshot')).weakNetwork;
  assert.ok(trace.active.active);
  assert.deepEqual([trace.active.baseDelayMs, trace.active.jitterMs, trace.active.rateBpsPerDirection, trace.active.lossPercent],
    [75, 30, 2000000, 3]);
  assert.ok(trace.active.outbound.counters.randomDrops > 0 && trace.active.outbound.counters.offered >= 250);
  assert.ok(trace.active.inbound.counters.offered > 0);
  await command({ type: 'restore_subscriber' }, 'subscriber_restored');
  await observeNetworkWindows(viewer, start, result.initial, 3, trace.recovered);
  trace.drained = (await command({ type: 'snapshot' }, 'snapshot')).weakNetwork;
  assert.equal(trace.drained.active, false);
  for (const direction of [trace.drained.inbound, trace.drained.outbound]) {
    const { offered, randomDrops, queueDrops, released, minReleaseDelayUs } = direction.counters;
    assert.equal(direction.queued, 0);
    assert.equal(offered, randomDrops + queueDrops + released);
    assert.ok(released > 0 && minReleaseDelayUs >= 45000);
  }
  const after = await stats(publisher);
  assert.ok(sameActiveTransport(after, publishing.local, before));
  assert.equal(after.audioSender, before.audioSender);
  assert.equal(after.videoSender, before.videoSender);
  assert.ok(after.audioSent > before.audioSent && after.videoSent > before.videoSent);
}

async function observeLoss(viewer, command, { local, video }) {
  const before = await stats(viewer);
  const started = performance.now();
  await command({ type: 'drop_video', primary: video.primary, rtx: video.rtx }, 'loss_armed');
  let outcome;
  while (performance.now() - started < 6000) {
    const after = await stats(viewer);
    const wire = (await command({ type: 'snapshot' }, 'snapshot')).loss;
    outcome = {
      wire,
      nacks: after.videoNacks - before.videoNacks,
      plis: after.videoPlis - before.videoPlis,
      browserRtx: after.videoRepairs - before.videoRepairs,
      decodedFrames: after.decoded - before.decoded,
      presentedFrames: after.presented - before.presented,
      audioSamples: after.samples - before.samples - (after.concealed - before.concealed),
      sameTransport: connected(after, local) && after.pairId === before.pairId,
      observedMs: Math.round(performance.now() - started),
    };
    if (outcome.wire.dropped && outcome.nacks > 0 &&
        outcome.wire.primaryRetransmits + outcome.wire.rtxSameTimestamp > 0 &&
        outcome.decodedFrames >= 12 && outcome.presentedFrames >= 8 && outcome.audioSamples >= 24000) break;
    await pause(100);
  }
  return outcome;
}

async function observeTwcc(command, baseline, verifyDrop) {
  const started = performance.now();
  let measurement;
  while (performance.now() - started < (checkTwcc ? 6000 : 1800)) {
    measurement = (await command({ type: 'snapshot' }, 'snapshot')).twcc;
    const { publisher, subscriber } = measurement;
    const newIngress = publisher.ackedInbound - (baseline?.publisher.ackedInbound ?? 0);
    const newEgress = subscriber.ackedOutbound - (baseline?.subscriber.ackedOutbound ?? 0);
    if (checkTwcc && publisher.extensionId && subscriber.extensionId && publisher.feedbackToBrowser >= 2 &&
        subscriber.feedbackFromBrowser >= 2 && newIngress >= 20 && newEgress >= 20 && subscriber.estimateBps > 0 &&
        (!verifyDrop || (subscriber.injectedDrops.length === 1 && subscriber.reportedDrops.includes(subscriber.injectedDrops[0])))) {
      return { ...measurement, newIngress, newEgress, passed: true };
    }
    await pause(100);
  }
  return { ...measurement, passed: !checkTwcc };
}

async function observeBurst(viewer, publisher, command, { local, video }, startPublisher) {
  const [before, senderBefore, nativeBefore] = await Promise.all([
    stats(viewer), stats(publisher), command({ type: 'snapshot' }, 'snapshot'),
  ]);
  const started = performance.now();
  let lastPresented = before.presented;
  let lastChange = started;
  let longestPresentationGapMs = 0;
  let presentationAtBurstEnd;
  await command({ type: 'drop_video', primary: video.primary, rtx: video.rtx, burst_ms: 1600 }, 'loss_armed');
  await startPublisher?.();
  let outcome;
  while (performance.now() - started < 8000) {
    const [after, senderAfter, native] = await Promise.all([
      stats(viewer), stats(publisher), command({ type: 'snapshot' }, 'snapshot'),
    ]);
    const now = performance.now();
    longestPresentationGapMs = Math.max(longestPresentationGapMs, now - lastChange);
    if (after.presented > lastPresented) {
      lastPresented = after.presented;
      lastChange = now;
    }
    if (native.burstEnded) presentationAtBurstEnd ??= after.presented;
    outcome = {
      wire: native.loss,
      subscriberPlisSent: after.videoPlis - before.videoPlis,
      subscriberPlisRead: native.subscriberPlis - nativeBefore.subscriberPlis,
      upstreamPliRequests: native.upstreamPliRequests - nativeBefore.upstreamPliRequests,
      publisherPlisReceived: senderAfter.videoPlisReceived - senderBefore.videoPlisReceived,
      publisherKeyFrames: senderAfter.videoKeyFramesSent - senderBefore.videoKeyFramesSent,
      subscriberKeyFrames: after.videoKeyFrames - before.videoKeyFrames,
      presentedFrames: after.presented - before.presented,
      presentedAfterBurst: presentationAtBurstEnd === undefined ? 0 : after.presented - presentationAtBurstEnd,
      audioSamples: after.samples - before.samples - (after.concealed - before.concealed),
      sameTransport: sameActiveTransport(after, local, before),
      longestPresentationGapMs: Math.round(longestPresentationGapMs),
      observedMs: Math.round(now - started),
    };
    if (outcome.wire.primaryDropped >= 20 && outcome.presentedAfterBurst >= 8 &&
        (!startPublisher || (outcome.upstreamPliRequests > 0 && outcome.publisherPlisReceived > 0 &&
          outcome.publisherKeyFrames >= 2 && outcome.subscriberKeyFrames > 0))) break;
    await pause(100);
  }
  return outcome;
}

function verifyBurst(measured, expectKeyframe) {
  assert.ok(measured.wire.primaryDropped >= 20 && measured.longestPresentationGapMs >= 1000,
    'missing sustained subscriber video loss');
  assert.ok(measured.presentedAfterBurst >= 8 && measured.audioSamples >= 48000 && measured.sameTransport,
    'no media recovery on the selected transport');
  if (expectKeyframe) {
    assert.ok(measured.subscriberPlisSent > 0 && measured.subscriberPlisRead > 0 &&
      measured.upstreamPliRequests > 0 && measured.publisherPlisReceived > 0, 'missing end-to-end RTCP PLI');
    assert.ok(measured.publisherKeyFrames >= 2 && measured.subscriberKeyFrames > 0, 'no regenerated keyframe');
  }
}

function launchFixture(executable, args) {
  const child = spawn(executable, args, { windowsHide: true });
  let stderr = '';
  child.stderr.setEncoding('utf8').on('data', data => { stderr += data; });
  child.on('error', error => { stderr += error.message; });
  child.stdin.on('error', error => { stderr += error.message; });
  const childClosed = new Promise(resolve => child.once('close', resolve));
  const lines = createInterface({ input: child.stdout });
  async function command(message, expected) {
    const response = once(lines, 'line', { signal: AbortSignal.timeout(8000) });
    child.stdin.write(`${JSON.stringify(message)}\n`);
    const [line] = await Promise.race([
      response,
      childClosed.then(code => { throw new Error(`fixture exited ${code}: ${stderr.trim()}`); }),
    ]);
    const parsed = JSON.parse(line);
    assert.equal(parsed.type, expected);
    return parsed;
  }
  return {
    command,
    get stderr() { return stderr.trim(); },
    async waitForExit() {
      child.stdin.end();
      assert.equal(await childClosed, 0, stderr);
    },
    async close() {
      if (child.exitCode === null) child.kill();
      await childClosed;
    },
  };
}

// The Rust adapters listen on IPv4 loopback. Chromium can also discover a peer-reflexive route.
const loopbackOffer = offer => offer.split('\r\n').filter(line =>
  !line.startsWith('a=candidate:') || line.split(' ')[4] === '127.0.0.1').join('\r\n');

async function runFir(browser, url, engine, result) {
  const publisher = await browser.newPage();
  const native = launchFixture(peerExecutable, [engine, '--bridge']);
  const peer = launchFixture(firSubscriber, []);
  const nativeSnapshot = () => native.command({ type: 'snapshot' }, 'snapshot');
  const peerSnapshot = () => peer.command({ type: 'snapshot' }, 'snapshot');
  const firLine = /^a=rtcp-fb:\d+ ccm fir\r?$/m;
  const firCounters = value => ({ received: value.subscriberFirs, forwarded: value.upstreamFirRequests });
  const publicMedia = ({ lastKey, ...media }) => {
    void lastKey;
    return media;
  };
  async function decodeKey(key) {
    return publisher.evaluate(async base64 => {
      const decoded = [];
      let decodeError;
      const decoder = new VideoDecoder({
        output(frame) {
          decoded.push([frame.displayWidth, frame.displayHeight]);
          frame.close();
        },
        error(error) { decodeError = error.message; },
      });
      try {
        decoder.configure({ codec: 'vp8' });
        decoder.decode(new EncodedVideoChunk({ type: 'key', timestamp: 0,
          data: Uint8Array.from(atob(base64), character => character.charCodeAt(0)) }));
        await decoder.flush();
        if (decodeError) throw new Error(decodeError);
        return decoded;
      } finally { if (decoder.state !== 'closed') decoder.close(); }
    }, key);
  }

  try {
    await publisher.goto(url, { timeout: 6000 });
    await openPage(publisher, 'sendonly');
    result.phase = 'fir-negotiation';
    const { sdp: offer } = await peer.command({ type: 'offer' }, 'offer');
    const { sdp: answer } = await native.command({ type: 'offer', sdp: loopbackOffer(offer), subscriber: true }, 'answer');
    await peer.command({ type: 'answer', sdp: answer }, 'answer_set');
    const pubOffer = await publisher.evaluate(() => globalThis.syncwave.offer(false));
    const { sdp: pubAnswer } = await native.command({ type: 'offer', sdp: loopbackOffer(pubOffer) }, 'answer');
    await publisher.evaluate(sdp => globalThis.syncwave.answer(sdp), pubAnswer);
    result.negotiated = [offer, answer, pubOffer, pubAnswer].map(sdp => firLine.test(sdp));
    assert.ok(result.negotiated.every(Boolean), 'both transports must negotiate ccm fir');

    result.phase = 'initial-fir-media';
    let initial;
    for (const deadline = performance.now() + 6000; performance.now() < deadline;) {
      initial = await peerSnapshot();
      if (initial.state === 'connected' && initial.media.videoFrames >= 12 && initial.media.keyFrames > 0 && initial.media.audioRtp >= 25) break;
      await pause(75);
    }
    assert.ok(initial && initial.state === 'connected' && initial.media.videoFrames >= 12 && initial.media.keyFrames > 0 && initial.media.audioRtp >= 25,
      'Pion subscriber did not receive initial audio and video');
    assert.deepEqual(await decodeKey(initial.media.lastKey), [[320, 180]]);
    result.initial = publicMedia(initial.media);

    result.phase = 'fir-wrong-track';
    const beforeWrong = firCounters(await nativeSnapshot());
    const wrong = await peer.command({ type: 'fir', target: 'audio', sequence: 19 }, 'fir_sent');
    assert.equal(wrong.targetSsrc, initial.media.audioSsrc);
    await pause(350);
    const afterWrong = firCounters(await nativeSnapshot());
    result.wrongTrack = { request: wrong, before: beforeWrong, after: afterWrong };
    assert.deepEqual(afterWrong, beforeWrong);

    result.phase = 'fir-live-video';
    result.requests = [];
    let priorRequestAt;
    for (const sequence of [251, 252]) {
      if (priorRequestAt !== undefined) await pause(Math.max(0, 600 - (performance.now() - priorRequestAt)));
      const [before, subscriberBefore, publisherBefore] = await Promise.all([nativeSnapshot(), peerSnapshot(), stats(publisher)]);
      const sentAt = performance.now();
      const intervalMs = priorRequestAt === undefined ? null : Math.round(sentAt - priorRequestAt);
      priorRequestAt = sentAt;
      const request = await peer.command({ type: 'fir', target: 'video', sequence }, 'fir_sent');
      assert.equal(request.targetSsrc, initial.media.videoSsrc);
      let outcome;
      let subscriberAfter;
      for (const deadline = performance.now() + 3500; performance.now() < deadline;) {
        const [after, current, publisherAfter] = await Promise.all([nativeSnapshot(), peerSnapshot(), stats(publisher)]);
        subscriberAfter = current;
        outcome = { request, intervalMs,
          nativeReceived: after.subscriberFirs - before.subscriberFirs,
          nativeForwarded: after.upstreamFirRequests - before.upstreamFirRequests,
          publisherReceived: publisherAfter.videoFirsReceived - publisherBefore.videoFirsReceived,
          publisherKeyFrames: publisherAfter.videoKeyFramesSent - publisherBefore.videoKeyFramesSent,
          subscriberKeyFrames: current.media.keyFrames - subscriberBefore.media.keyFrames,
          subscriberAudioPackets: current.media.audioRtp - subscriberBefore.media.audioRtp,
          subscriberConnected: current.state === 'connected',
          samePublisherTransport: sameActiveTransport(publisherAfter, ufrag(pubOffer), publisherBefore),
        };
        if (outcome.nativeReceived && outcome.nativeForwarded && outcome.publisherReceived && outcome.publisherKeyFrames &&
            outcome.subscriberKeyFrames && outcome.subscriberAudioPackets) break;
        await pause(75);
      }
      result.requests.push(outcome);
      assert.ok(outcome && outcome.nativeReceived === 1 && outcome.nativeForwarded === 1 && outcome.publisherReceived === 1 &&
        outcome.publisherKeyFrames > 0 && outcome.subscriberKeyFrames > 0 && outcome.subscriberAudioPackets > 0 &&
        outcome.subscriberConnected && outcome.samePublisherTransport, `FIR chain incomplete: ${JSON.stringify(outcome)}`);
      outcome.decoded = await decodeKey(subscriberAfter.media.lastKey);
      assert.deepEqual(outcome.decoded, [[320, 180]]);
    }

    result.phase = 'fir-retired-subscription';
    await native.command({ type: 'retire_subscription' }, 'subscription_retired');
    await pause(120);
    const [retiredMediaBefore, retiredPublisherBefore] = await Promise.all([peerSnapshot(), stats(publisher)]);
    const beforeRetired = firCounters(await nativeSnapshot());
    const retired = await peer.command({ type: 'fir', target: 'video', sequence: 253 }, 'fir_sent');
    await pause(350);
    const [retiredMediaAfter, retiredPublisherAfter, retiredNativeAfter] = await Promise.all([peerSnapshot(), stats(publisher), nativeSnapshot()]);
    const afterRetired = firCounters(retiredNativeAfter);
    const publisherStillSending = retiredPublisherAfter.videoSent > retiredPublisherBefore.videoSent &&
      sameActiveTransport(retiredPublisherAfter, ufrag(pubOffer), retiredPublisherBefore);
    result.retired = { request: retired, before: beforeRetired, after: afterRetired, publisherStillSending,
      receivedAfterRetire: [retiredMediaAfter.media.audioRtp - retiredMediaBefore.media.audioRtp,
        retiredMediaAfter.media.videoRtp - retiredMediaBefore.media.videoRtp] };
    assert.equal(retired.targetSsrc, initial.media.videoSsrc);
    assert.equal(afterRetired.forwarded, beforeRetired.forwarded);
    assert.ok(publisherStillSending && retiredMediaAfter.state === 'connected');
    assert.deepEqual(result.retired.receivedAfterRetire, [0, 0]);
    await publisher.evaluate(() => globalThis.syncwave.close());
    await Promise.all([native.command({ type: 'finish' }, 'finished'), peer.command({ type: 'finish' }, 'finished')]);
    await Promise.all([native.waitForExit(), peer.waitForExit()]);
    result.phase = 'passed';
  } finally {
    await Promise.all([native.close(), peer.close(), publisher.close()]);
    if (native.stderr) result.candidateStderr = native.stderr;
    if (peer.stderr) result.subscriberStderr = peer.stderr;
  }
}

async function run(browser, url, engine, result) {
  const publisher = await browser.newPage();
  const viewer = bridge ? await browser.newPage() : publisher;
  const pages = bridge ? [publisher, viewer] : [publisher];
  const fixture = launchFixture(peerExecutable, [engine, ...(bridge ? ['--bridge'] : []), ...h264Options, ...h264SendOptions, ...twccOptions]);
  const { command } = fixture;
  async function signal(page, restart) {
    const offer = await page.evaluate(flag => globalThis.syncwave.offer(flag), restart);
    const { sdp } = await command({ type: 'offer', sdp: loopbackOffer(offer), subscriber: bridge && page === viewer }, 'answer');
    await page.evaluate(value => globalThis.syncwave.answer(value), sdp);
    return { local: ufrag(offer), remote: ufrag(sdp), video: h264 || impairments ? videoBinding(sdp) : null,
      offeredVideo: h264 ? videoBinding(offer) : null };
  }
  try {
    await Promise.all(pages.map(page => page.goto(url, { timeout: 6000 })));
    await openPage(publisher, bridge ? 'sendonly' : 'sendrecv');
    if (bridge) await openPage(viewer, 'recvonly');
    if (expectTlsRejection) {
      result.phase = 'untrusted-turn-tls';
      const probe = await browser.newPage();
      try {
        await probe.goto(tlsEndpoint.href, { timeout: 5000 }).catch(error => {
          result.certificateError = error.message.match(/net::ERR_[A-Z_]+/)?.[0] ?? error.message;
        });
      } finally {
        await probe.close();
      }
      assert.equal(result.certificateError, 'net::ERR_CERT_AUTHORITY_INVALID');
      await signal(viewer, false);
      await signal(publisher, false);
      for (const deadline = performance.now() + 4500; performance.now() < deadline;) {
        result.rejectedPeers = (await Promise.all(pages.map(stats))).map(publicStats);
        if (result.rejectedPeers.every(side => side.iceErrors.some(error => error.code === 701))) break;
        await pause(100);
      }
      assert.ok(result.rejectedPeers.every(side => side.iceErrors.some(error => error.code === 701) &&
        side.connection !== 'connected' && !side.pairId && side.audioSent + side.videoSent + side.audioPackets + side.videoPackets === 0),
      'both Chromium peers must reject the relay and transmit no media');
      const finished = await command({ type: 'finish' }, 'finished');
      assert.equal(finished.audioPackets + finished.videoPackets, 0);
      await fixture.waitForExit();
      await Promise.all(pages.map(page => page.evaluate(() => globalThis.syncwave.close())));
      result.phase = 'passed';
      return;
    }
    result.phase = 'initial';
    const start = await signal(viewer, false);
    let publishing;
    if (bridge) {
      result.phase = 'subscriber-without-publisher';
      await observe(viewer, start.local, undefined, true);
      await pause(400);
      const quiet = publicStats(await stats(viewer));
      assert.deepEqual(quiet.directions, ['recvonly', 'recvonly']);
      assert.equal(quiet.audioPackets + quiet.videoPackets, 0);
      result.beforePublish = quiet;
      result.phase = 'publish';
      if (startupLoss) {
        result.phase = 'subscriber-startup-keyframe-loss';
        result.burst = await observeBurst(viewer, publisher, command, start, async () => {
          publishing = await signal(publisher, false);
        });
        verifyBurst(result.burst, true);
      } else {
        publishing = await signal(publisher, false);
      }
      assert.notEqual(publishing.remote, start.remote);
    }
    if (h264) {
      result.negotiated = { receiverOffer: start.offeredVideo, receiver: start.video,
        publisherOffer: publishing?.offeredVideo, publisher: publishing?.video };
      assert.ok(matchesVideoFmtp(start.video.fmtp) && (!publishing || matchesSenderFmtp(publishing.video.fmtp)),
        'H.264 SDP changed the requested profile or mode');
    }
    result.initial = await observe(viewer, start.local);
    if (weakSeed !== null) {
      result.phase = 'subscriber-weak-network';
      await verifyWeakSubscriber(viewer, publisher, command, result, start, publishing);
    }
    if (twccOptions.length) {
      result.phase = 'initial-transport-feedback';
      result.twcc = { initial: await observeTwcc(command) };
      assert.ok(result.twcc.initial.passed, `missing initial bidirectional TWCC: ${JSON.stringify(result.twcc.initial)}`);
    }
    if (loss) {
      result.phase = 'subscriber-single-packet-loss';
      result.loss = await observeLoss(viewer, command, start);
      const measured = result.loss;
      assert.ok(measured.wire.dropped && measured.nacks > 0, 'subscriber must NACK the injected video gap');
      assert.ok(measured.wire.rtx !== null && measured.wire.rtxSameTimestamp > 0 && measured.browserRtx > 0,
        'VP8 RTX was not negotiated, sent on the wire and received');
      assert.ok(measured.sameTransport && measured.decodedFrames >= 12 && measured.presentedFrames >= 8 &&
        measured.audioSamples >= 24000, 'media did not recover on the selected transport');
      if (checkTwcc) {
        result.phase = 'transport-feedback-loss';
        result.twcc.loss = await observeTwcc(command, result.twcc.initial, true);
        assert.ok(result.twcc.loss.passed, `TWCC did not report the injected transport sequence: ${JSON.stringify(result.twcc.loss)}`);
      }
    }
    if (burst) {
      result.phase = 'subscriber-video-burst';
      result.burst = await observeBurst(viewer, publisher, command, start);
      verifyBurst(result.burst, false);
    }
    const senderBeforeRestart = bridge ? await stats(publisher) : null;

    result.phase = 'restart';
    const restart = await signal(viewer, true);
    if (h264) {
      result.negotiated.afterRestart = restart.video;
      assert.deepEqual(restart.video, start.video);
    }
    result.credentials = { localChanged: start.local !== restart.local, remoteChanged: start.remote !== restart.remote };
    assert.deepEqual(result.credentials, { localChanged: true, remoteChanged: true });
    result.restart = await observe(viewer, restart.local, result.initial);
    if (checkTwcc) {
      result.phase = 'post-restart-transport-feedback';
      result.twcc.restart = await observeTwcc(command, result.twcc.loss ?? result.twcc.initial);
      assert.ok(result.twcc.restart.passed, `TWCC did not advance after ICE restart: ${JSON.stringify(result.twcc.restart)}`);
    }
    if (bridge) {
      const afterRestart = await stats(publisher);
      result.publisher = { beforeRestart: publicStats(senderBeforeRestart), afterRestart: publicStats(afterRestart) };
      assert.ok(sameActiveTransport(afterRestart, publishing.local, senderBeforeRestart),
        `publisher changed selected route during subscriber restart: ${JSON.stringify(result.publisher)}`);
      const sender = await observe(publisher, publishing.local, undefined, true);
      result.publisher.confirmed = sender;
      assert.deepEqual(sender.directions, ['sendonly', 'sendonly']);
      assert.equal(sender.audioPackets + sender.videoPackets, 0);
      assert.equal(result.restart.audioSent + result.restart.videoSent, 0);
      assert.ok(sameActiveTransport(senderBeforeRestart, publishing.local, senderBeforeRestart));
      assert.equal(sender.pairId, senderBeforeRestart.pairId);
      assert.equal(sender.audioSender, senderBeforeRestart.audioSender);
      assert.equal(sender.videoSender, senderBeforeRestart.videoSender);
      assert.ok(sender.audioSent > senderBeforeRestart.audioSent && sender.videoSent > senderBeforeRestart.videoSent);
      if (h264) {
        assert.equal(sender.videoSenderCodec, videoFormat.mime);
        assert.ok(matchesSenderFmtp(sender.videoSenderFmtp), 'publisher selected a different H.264 profile or mode');
        assert.equal(sender.videoSourceError, null);
      }

      result.phase = 'publisher-stop';
      await publisher.evaluate(() => globalThis.syncwave.stopSending());
      if (checkTwcc) {
        result.subscriptionRetirement = await command({ type: 'retire_subscription' }, 'subscription_retired');
      }
      const stoppedAt = performance.now();
      let stableSince = stoppedAt;
      let last;
      const drainEvents = [];
      while (performance.now() - stoppedAt < 3000) {
        const view = await stats(viewer);
        const native = await command({ type: 'snapshot' }, 'snapshot');
        assert.ok(sameActiveTransport(view, restart.local, result.restart), `subscriber transport changed at ${Math.round(performance.now() - stoppedAt)} ms: ${JSON.stringify({
          ...publicStats(view), sameIceGeneration: view.iceLocalUfrag === restart.local,
        })}`);
        const received = [view.audioPackets, view.videoPackets];
        const forwarded = [native.audioPackets, native.videoPackets];
        const counters = [...received, ...forwarded];
        const now = performance.now();
        if (!last || counters.some((value, index) => value !== last[index])) {
          stableSince = now;
          drainEvents.push({ ms: Math.round(now - stoppedAt), received, forwarded,
            videoNacks: view.videoNacks, videoRepairs: view.videoRepairs });
        }
        last = counters;
        if (now - stableSince >= 800) {
          result.afterStop = { received, forwarded, drainMs: Math.round(stableSince - stoppedAt), quietMs: Math.round(now - stableSince) };
          break;
        }
        await pause(100);
      }
      if (!result.afterStop) {
        result.stopTrace = drainEvents;
        result.h264Packets = (await command({ type: 'snapshot' }, 'snapshot')).h264Packets;
        throw new Error(`no 800 ms stable packet window within three seconds: ${last}`);
      }
    }

    result.phase = 'cleanup';
    const finished = await command({ type: 'finish' }, 'finished');
    result.forwarded = { audioPackets: finished.audioPackets, videoPackets: finished.videoPackets };
    result.udpProbeResets = finished.udpProbeResets;
    assert.ok(finished.audioPackets > 0 && finished.videoPackets > 0);
    if (h264) {
      result.h264Packets = finished.h264Packets;
      assert.ok(result.h264Packets.sps.length && result.h264Packets.malformed === 0 && result.h264Packets.other === 0,
        'missing SPS or unexpected H.264 packet format');
      if (videoFormat.mode === '0') assert.equal(result.h264Packets.stapA + result.h264Packets.fuA, 0);
      if (videoFormat.texture) assert.ok(result.h264Packets.fuA > 0, 'texture case did not exercise FU-A fragmentation');
      if (h264Send && videoFormat.profile.startsWith('64')) {
        assert.ok(result.h264Packets.sps.every(sps => sps.startsWith('64')), 'publisher emitted a different H.264 profile class');
      }
      if (videoFormat.webCodecsSource) {
        assert.ok(result.h264Packets.sps.every(sps => sps.startsWith('4d') && !(Number.parseInt(sps.slice(2, 4), 16) & 0x80)),
          'publisher did not emit a Main profile SPS');
      }
    }
    if (bridge) assert.deepEqual([finished.audioPackets, finished.videoPackets], result.afterStop.forwarded);
    await fixture.waitForExit();
    await Promise.all(pages.map(page => page.evaluate(() => globalThis.syncwave.close())));
    result.phase = 'passed';
  } finally {
    await fixture.close();
    await Promise.all(pages.map(page => page.close()));
    if (fixture.stderr) result.candidateStderr = fixture.stderr;
  }
}

const server = createServer((_request, response) => {
  response.setHeader('Content-Type', 'text/html; charset=utf-8');
  response.end('<!doctype html><title>Syncwave Rust peer fixture</title>');
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
let browser;
let trustedProfile;
try {
  const browserOptions = { executablePath, timeout: 10000, args: [
    '--allow-loopback-in-peer-connection', '--autoplay-policy=no-user-gesture-required',
    ...(tlsRelay ? [`--host-resolver-rules=MAP ${tlsEndpoint.hostname} 127.0.0.1`, '--no-proxy-server'] : []),
  ] };
  if (turnProfileRoot) {
    const { launchWithTurnFixtureTrust } = await import('./chromium-fixture-trust.mjs');
    trustedProfile = await launchWithTurnFixtureTrust(chromium, browserOptions, tlsEndpoint, turnProfileRoot);
    browser = trustedProfile.browser;
  } else {
    browser = await chromium.launch(browserOptions);
  }
  const results = [];
  for (const engine of candidates) {
    const result = { engine };
    results.push(result);
    try {
      await (firSubscriber ? runFir : run)(browser, `http://127.0.0.1:${server.address().port}/`, engine, result);
    } catch (error) {
      result.error = error.message;
      process.exitCode = 1;
    }
  }
  console.log(JSON.stringify({ chromium: trustedProfile?.version ?? browser.version(), mode: bridge ? 'bridge' : 'loopback',
    feedback: firSubscriber ? 'fir-pion-subscriber' : twccOptions[0] ?? null,
    turnTlsExpectedRejection: expectTlsRejection,
    turnProfileTrust: trustedProfile?.evidence ?? null,
    impairment: loss ? 'single-video-packet' : burst ? 'steady-video-burst' : startupLoss ? 'startup-video-burst'
      : weakSeed !== null ? 'subscriber-weak-network' : null,
    videoFormat,
    route: turnUrl ? `turn-${relayTransport}` : 'direct-udp', results }, null, 2));
} finally {
  try {
    if (trustedProfile) await trustedProfile.dispose();
    else await browser?.close();
  } finally {
    await new Promise(resolve => server.close(resolve));
  }
}
