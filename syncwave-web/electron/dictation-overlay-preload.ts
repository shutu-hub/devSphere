import { contextBridge, ipcRenderer } from 'electron';

contextBridge.exposeInMainWorld('syncwaveDictationOverlay', Object.freeze({
  read: () => ipcRenderer.invoke('dictation:overlay:action', 'read'),
  stop: () => ipcRenderer.invoke('dictation:overlay:action', 'stop'),
  cancel: () => ipcRenderer.invoke('dictation:overlay:action', 'cancel'),
  copy: () => ipcRenderer.invoke('dictation:overlay:action', 'copy'),
  subscribe: (listener: (view: unknown) => void) => {
    if (typeof listener !== 'function') throw new TypeError('Invalid overlay listener');
    const receive = (_event: unknown, view: unknown) => listener(view);
    ipcRenderer.on('dictation:overlay:update', receive);
    return () => ipcRenderer.removeListener('dictation:overlay:update', receive);
  },
}));
