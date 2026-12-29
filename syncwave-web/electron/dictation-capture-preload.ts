import { contextBridge, ipcRenderer } from 'electron';

contextBridge.exposeInMainWorld('dictationCapture', Object.freeze({
  signal: (code: unknown) => ipcRenderer.send('dictation:capture:signal', code),
  frame: (frame: unknown) => ipcRenderer.send('dictation:capture:frame', frame),
  onCommand: (listener: (value: unknown) => void) => {
    if (typeof listener !== 'function') throw new TypeError('Invalid capture listener');
    ipcRenderer.on('dictation:capture:command', (_event, command) => listener(command));
  },
}));
