const outputRate = 16_000;
const frameSamples = 320;
const radius = 32;
const phases = 128;

export class PcmFrames {
  constructor(rate, emit) {
    this.rate = rate;
    this.emit = emit;
    this.samples = [];
    this.base = 0;
    this.position = 0;
    this.frame = new ArrayBuffer(2 * frameSamples);
    this.view = new DataView(this.frame);
    this.size = 0;
    this.closed = false;
    if (rate !== outputRate) {
      const cutoff = 0.44 * Math.min(1, outputRate / rate);
      this.kernels = Array.from({ length: phases }, (_, phase) => {
        const filter = [];
        let sum = 0;
        for (let offset = -radius + 1; offset <= radius; offset += 1) {
          const x = offset - phase / phases;
          const sinc = x === 0 ? 2 * cutoff : Math.sin(2 * Math.PI * cutoff * x) / (Math.PI * x);
          const window = 0.42 + 0.5 * Math.cos(Math.PI * x / radius) + 0.08 * Math.cos(2 * Math.PI * x / radius);
          const coefficient = sinc * window;
          sum += coefficient;
          filter.push(coefficient);
        }
        return filter.map(coefficient => coefficient / sum);
      });
    }
  }

  push(input) {
    if (this.closed) return;
    if (!this.kernels) {
      for (const sample of input) this.write(sample);
      return;
    }
    for (const sample of input) this.samples.push(sample);
    this.process(false);
  }

  process(flush) {
    const end = this.base + this.samples.length;
    const limit = flush ? end : end - radius;
    while (this.position < limit * outputRate) {
      const integer = Math.floor(this.position / outputRate);
      const phase = Math.floor((this.position % outputRate) * phases / outputRate);
      const coefficients = this.kernels[phase];
      let value = 0;
      for (let index = 0; index < coefficients.length; index += 1) {
        value += (this.samples[integer - radius + 1 + index - this.base] ?? 0) * coefficients[index];
      }
      this.write(value);
      this.position += this.rate;
    }
    const discard = Math.max(0, Math.floor(this.position / outputRate) - radius - this.base);
    this.samples.splice(0, discard);
    this.base += discard;
  }

  write(sample) {
    const bounded = Number.isFinite(sample) ? Math.max(-1, Math.min(1, sample)) : 0;
    this.view.setInt16(2 * this.size, Math.round(bounded * (bounded < 0 ? 32_768 : 32_767)), true);
    this.size += 1;
    if (this.size === frameSamples) {
      this.emit(this.frame);
      this.frame = new ArrayBuffer(2 * frameSamples);
      this.view = new DataView(this.frame);
      this.size = 0;
    }
  }

  finish() {
    if (this.closed) return;
    this.closed = true;
    if (this.kernels) this.process(true);
    if (this.size) this.emit(this.frame.slice(0, 2 * this.size));
    this.samples.length = 0;
  }
}
