import { PcmFrames } from './pcm.mjs';

class DictationProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.active = true;
    this.pending = 0;
    this.frames = new PcmFrames(sampleRate, frame => {
      if (this.pending >= 25) {
        this.active = false;
        this.port.postMessage('overflow');
        return;
      }
      this.pending += 1;
      this.port.postMessage(frame, [frame]);
    });
    this.port.onmessage = event => {
      if (event.data === 'ack' && this.pending > 0) this.pending -= 1;
      if (event.data === 'flush' && this.active) {
        this.active = false;
        this.frames.finish();
        this.port.postMessage('flushed');
      }
    };
  }

  process(inputs) {
    const input = inputs[0]?.[0];
    if (this.active && input) this.frames.push(input);
    return this.active;
  }
}

registerProcessor('syncwave-dictation', DictationProcessor);
