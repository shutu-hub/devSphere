const bridge = window.dictationCapture;
let stream;
let context;
let processor;
let ended = false;

function dispose() {
  ended = true;
  stream?.getTracks().forEach(track => track.stop());
  processor?.disconnect();
  void context?.close().catch(() => {});
}

function failed(code) {
  if (ended) return;
  dispose();
  bridge.signal(code);
}

async function start() {
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      video: false,
    });
    if (ended) {
      stream.getTracks().forEach(track => track.stop());
      return;
    }
    context = new AudioContext({ latencyHint: 'interactive' });
    await context.audioWorklet.addModule(new URL('./processor.mjs', location.href));
    if (ended) return;
    context.createMediaStreamSource(stream).connect(processor = new AudioWorkletNode(context, 'syncwave-dictation'));
    // The processor writes silence to its output, which keeps the graph pulled without monitoring the microphone.
    processor.connect(context.destination);
    processor.port.onmessage = event => {
      if (ended) return;
      if (event.data === 'flushed') {
        dispose();
        bridge.signal('flushed');
      } else if (event.data === 'overflow') {
        failed('capture_backpressure');
      } else if (event.data instanceof ArrayBuffer) {
        bridge.frame(event.data);
      }
    };
    processor.onprocessorerror = () => failed('capture_failed');
    for (const track of stream.getAudioTracks()) track.addEventListener('ended', () => failed('device_lost'), { once: true });
    await context.resume();
    if (!ended) bridge.signal('recording');
  } catch (error) {
    failed(error?.name === 'NotAllowedError' ? 'mic_denied' : 'capture_failed');
  }
}

bridge.onCommand(command => {
  if (command === 'ack' && !ended) processor?.port.postMessage('ack');
  if (command === 'start' && !ended && !stream) void start();
  if (command === 'cancel') dispose();
  if (command === 'stop' && !ended) {
    if (processor) processor.port.postMessage('flush');
    else {
      dispose();
      bridge.signal('flushed');
    }
  }
});
bridge.signal('loaded');
