export function h264FrameNals(data) {
  const bytes = new Uint8Array(data);
  const nals = [];
  const record = (offset, length) => {
    if (length > 0 && !(bytes[offset] & 0x80)) nals.push({ offset, length, type: bytes[offset] & 0x1f });
  };
  const prefixAt = offset => {
    if (bytes[offset] !== 0 || bytes[offset + 1] !== 0) return 0;
    if (bytes[offset + 2] === 1) return 3;
    return bytes[offset + 2] === 0 && bytes[offset + 3] === 1 ? 4 : 0;
  };
  const firstPrefix = prefixAt(0);
  if (firstPrefix) {
    let nal = firstPrefix;
    for (let i = nal; i < bytes.length; i++) {
      const prefix = prefixAt(i);
      if (!prefix) continue;
      record(nal, i - nal);
      nal = i + prefix;
      i = nal - 1;
    }
    record(nal, bytes.length - nal);
    return { format: 'annex-b', nals };
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let offset = 0;
  while (offset + 4 <= bytes.length) {
    const length = view.getUint32(offset);
    const nal = offset + 4;
    if (length === 0 || nal + length > bytes.length || bytes[nal] & 0x80) return { format: 'unknown', nals: [] };
    record(nal, length);
    offset = nal + length;
  }
  return offset > 0 && offset === bytes.length ? { format: 'avcc', nals } : { format: 'unknown', nals: [] };
}

export function spsFromH264Frame(data) {
  const bytes = new Uint8Array(data);
  const { format, nals } = h264FrameNals(bytes);
  const sps = nals.filter(nal => nal.type === 7 && nal.length >= 4).map(({ offset }) =>
    Array.from(bytes.subarray(offset + 1, offset + 4), byte => byte.toString(16).padStart(2, '0')).join(''));
  return { format, sps };
}

export const h264SpsWorker = `
${h264FrameNals}
${spsFromH264Frame}
self.addEventListener('rtctransform', ({ transformer: { readable, writable, options } }) => {
  let examined = 0;
  const observed = new Set();
  readable.pipeThrough(new TransformStream({
    transform(frame, controller) {
      if (examined < 120) {
        examined++;
        if (options?.captureAccessUnits && examined <= 8 && frame.data.byteLength <= 262144) {
          const bytes = new Uint8Array(frame.data);
          let binary = '';
          for (const byte of bytes) binary += String.fromCharCode(byte);
          self.postMessage({ encoded: { data: btoa(binary), type: frame.type, timestamp: frame.timestamp } });
        }
        const { format, sps } = spsFromH264Frame(frame.data);
        for (const profile of sps) {
          if (observed.has(profile)) continue;
          observed.add(profile);
          self.postMessage({ format, profile, examined });
        }
        if (examined === 120 && observed.size === 0) self.postMessage({ format, examined, missingSps: true });
      }
      controller.enqueue(frame);
    },
  })).pipeTo(writable).catch(error => self.postMessage({ error: error.name }));
});`;

export const h264MainWorker = `
self.addEventListener('rtctransform', ({ transformer: { readable, writable, options: { frames } } }) => {
  let next = 0;
  readable.pipeThrough(new TransformStream({
    transform(frame, controller) {
      frame.data = frames[next++ % frames.length].slice(0);
      controller.enqueue(frame);
    },
  })).pipeTo(writable).catch(error => self.postMessage(error.name));
});`;
