const { Room, RoomEvent, Track } = LivekitClient;
const connections = new Set();
const BrowserPeerConnection = window.RTCPeerConnection;
window.RTCPeerConnection = class extends BrowserPeerConnection {
  constructor(...args) {
    super(...args);
    connections.add(this);
  }
};

let options;
let result;
let stop;
let audioState;
let setRemoteMute;
window.fixture = {
  configure(value) { options = value; },
  status() { return result; },
  async paths() {
    const paths = [];
    for (const connection of connections) {
      if (connection.connectionState !== 'connected') continue;
      const stats = await connection.getStats();
      const selectedPairs = new Set();
      for (const stat of stats.values()) {
        if (stat.type === 'transport' && stat.selectedCandidatePairId) selectedPairs.add(stat.selectedCandidatePairId);
      }
      for (const pair of stats.values()) {
        if (pair.type !== 'candidate-pair') continue;
        const selected = selectedPairs.has(pair.id)
          || (selectedPairs.size === 0 && pair.nominated && pair.state === 'succeeded');
        if (!selected) continue;
        const local = stats.get(pair.localCandidateId);
        const remote = stats.get(pair.remoteCandidateId);
        paths.push({
          protocol: (local?.protocol ?? remote?.protocol)?.toLowerCase(),
          localType: local?.candidateType,
          remoteType: remote?.candidateType,
          relayProtocol: local?.relayProtocol ?? null,
        });
      }
    }
    return paths;
  },
  async diagnostics() {
    const states = [];
    for (const connection of connections) {
      const counters = [];
      for (const stat of (await connection.getStats()).values()) {
        if (stat.type === 'inbound-rtp' || stat.type === 'outbound-rtp') {
          counters.push({
            type: stat.type, kind: stat.kind, framesDecoded: stat.framesDecoded,
            packetsReceived: stat.packetsReceived, packetsSent: stat.packetsSent,
            totalAudioEnergy: stat.totalAudioEnergy, totalSamplesReceived: stat.totalSamplesReceived,
          });
        }
      }
      states.push({ connection: connection.connectionState, ice: connection.iceConnectionState, counters });
    }
    return { result, states, audioState: audioState?.(), paths: await window.fixture.paths() };
  },
  async disconnect() { await stop?.(); },
  muteRemote(value) { setRemoteMute?.(value); },
};

document.querySelector('button').addEventListener('click', async () => {
  const audioContext = new AudioContext();
  const room = new Room({ adaptiveStream: false, dynacast: false });
  const oscillator = audioContext.createOscillator();
  const audioOutput = audioContext.createMediaStreamDestination();
  const volume = audioContext.createGain();
  oscillator.frequency.value = options.frequency;
  volume.gain.value = 0.2;
  oscillator.connect(volume).connect(audioOutput);

  const canvas = document.createElement('canvas');
  canvas.width = 160;
  canvas.height = 120;
  const context = canvas.getContext('2d');
  let frame = 0;
  const draw = () => {
    context.fillStyle = frame++ % 2 ? '#00c080' : '#2040de';
    context.fillRect(0, 0, canvas.width, canvas.height);
  };
  draw();
  const videoStream = canvas.captureStream(20);
  const drawTimer = setInterval(draw, 67);
  const remoteVideo = document.createElement('video');
  remoteVideo.autoplay = true;
  remoteVideo.playsInline = true;
  remoteVideo.muted = true;
  const remoteAudio = document.createElement('audio');
  remoteAudio.autoplay = true;
  document.body.append(remoteVideo, remoteAudio);
  const analyser = audioContext.createAnalyser();
  if (options.windowsOutput) {
    remoteAudio.volume = options.outputVolume;
    setRemoteMute = (muted) => { remoteAudio.muted = muted; };
  } else {
    const silence = audioContext.createGain();
    silence.gain.value = 0;
    const audioElement = audioContext.createMediaElementSource(remoteAudio);
    audioElement.connect(analyser);
    analyser.connect(silence).connect(audioContext.destination);
  }
  let playbackError;
  audioState = () => ({
    context: audioContext.state,
    paused: remoteAudio.paused,
    time: remoteAudio.currentTime,
    volume: remoteAudio.volume,
    muted: remoteAudio.muted,
    playbackError,
    receivedTrack: remoteAudio.srcObject?.getAudioTracks().length,
  });

  const timingStart = performance.now();
  let firstAudioMs = null;
  let firstVideoMs = null;
  let maxRms = 0;
  let decodedFrames = 0;
  let scan;
  const samples = new Float32Array(analyser.fftSize);
  const onVideoFrame = () => {
    decodedFrames++;
    firstVideoMs ??= performance.now() - timingStart;
    remoteVideo.requestVideoFrameCallback(onVideoFrame);
  };
  remoteVideo.requestVideoFrameCallback(onVideoFrame);

  room.on(RoomEvent.TrackSubscribed, (track) => {
    if (track.kind === Track.Kind.Video) track.attach(remoteVideo);
    if (track.kind === Track.Kind.Audio) {
      track.attach(remoteAudio);
      void remoteAudio.play().catch((error) => { playbackError = error.name; });
    }
  });
  stop = async () => {
    clearInterval(drawTimer);
    clearInterval(scan);
    oscillator.stop();
    for (const track of [...videoStream.getTracks(), ...audioOutput.stream.getTracks()]) track.stop();
    await room.disconnect();
    await audioContext.close();
  };

  try {
    await audioContext.resume();
    oscillator.start();
    result = { stage: 'connecting' };
    await room.connect(options.signalUrl, options.token, { rtcConfig: { iceServers: [] } });
    result = { stage: 'publishing' };
    await room.localParticipant.publishTrack(audioOutput.stream.getAudioTracks()[0], {
      source: Track.Source.Microphone,
    });
    await room.localParticipant.publishTrack(videoStream.getVideoTracks()[0], {
      source: Track.Source.Camera, videoCodec: 'vp8', simulcast: false,
    });
    scan = setInterval(() => {
      analyser.getFloatTimeDomainData(samples);
      const rms = Math.sqrt(samples.reduce((sum, sample) => sum + sample * sample, 0) / samples.length);
      maxRms = Math.max(maxRms, rms);
      if (rms > 0.02) firstAudioMs ??= performance.now() - timingStart;
      result = { firstAudioMs, firstVideoMs, maxRms, decodedFrames, videoWidth: remoteVideo.videoWidth };
    }, 40);
  } catch (error) {
    result = { error: error.message };
  }
}, { once: true });
