import { contextBridge, ipcRenderer } from 'electron';

function subscribe(channel: string, listener: (payload: unknown) => void) {
  if (typeof listener !== 'function') throw new TypeError('Invalid listener');
  const handler = (_event: unknown, payload: unknown) => listener(payload);
  ipcRenderer.on(channel, handler);
  return () => ipcRenderer.removeListener(channel, handler);
}

contextBridge.exposeInMainWorld('syncwave', Object.freeze({
  getAppInfo: () => ipcRenderer.invoke('desktop:info'),
  checkHealth: (serviceId: string) => ipcRenderer.invoke('desktop:health', serviceId),
  auth: Object.freeze({
    register: (input: { username: string; password: string; display_name?: string }) =>
      ipcRenderer.invoke('auth:register', input),
    login: (input: { username: string; password: string }) => ipcRenderer.invoke('auth:login', input),
    me: () => ipcRenderer.invoke('auth:me'),
    logout: () => ipcRenderer.invoke('auth:logout'),
    onExpired: (listener: () => void) => subscribe('auth:expired', () => listener()),
  }),
  chat: Object.freeze({
    request: (input: unknown) => ipcRenderer.invoke('chat:request', input),
    realtime: Object.freeze({
      connect: () => ipcRenderer.invoke('chat:realtime:connect'),
      disconnect: () => ipcRenderer.invoke('chat:realtime:disconnect'),
      presenceSubscriptions: (input: unknown) =>
        ipcRenderer.invoke('chat:realtime:presenceSubscriptions', input),
      onState: (listener: (state: unknown) => void) =>
        subscribe('chat:realtime:state', listener),
      onFrame: (listener: (frame: unknown) => void) =>
        subscribe('chat:realtime:frame', listener),
    }),
  }),
  dictation: Object.freeze({
    available: () => ipcRenderer.invoke('dictation:available'),
    start: (id: string) => ipcRenderer.invoke('dictation:start', id),
    stop: (id: string) => ipcRenderer.invoke('dictation:stop', id),
    cancel: (id: string) => ipcRenderer.invoke('dictation:cancel', id),
    copy: (id: string) => ipcRenderer.invoke('dictation:copy', id),
    discard: (id: string) => ipcRenderer.invoke('dictation:discard', id),
    preferences: () => ipcRenderer.invoke('dictation:preferences:get'),
    savePreferences: (input: unknown) => ipcRenderer.invoke('dictation:preferences:set', input),
    clearHotkey: () => ipcRenderer.invoke('dictation:hotkey:clear'),
    onPreferences: (listener: (payload: unknown) => void) => subscribe('dictation:preferences', listener),
    onHotkey: (listener: (payload: unknown) => void) => subscribe('dictation:hotkey', listener),
    onUpdate: (listener: (payload: unknown) => void) => subscribe('dictation:update', listener),
  }),
  rtc: Object.freeze({
    available: () => ipcRenderer.invoke('rtc:available'),
    authorize: (callId: string, purpose: 'connect' | 'microphone' | 'camera' | 'speaker') => ipcRenderer.invoke('rtc:authorize', callId, purpose),
    displaySources: (callId: string) => ipcRenderer.invoke('rtc:list-display-sources', callId),
    prepareDisplay: (callId: string, sourceId: string) => ipcRenderer.invoke('rtc:prepare-display', callId, sourceId),
    release: (callId: string) => ipcRenderer.invoke('rtc:release', callId),
    microphoneState: (callId: string, enabled: boolean) => ipcRenderer.invoke('rtc:microphone-state', callId, enabled),
  }),
  agent: Object.freeze({
    status: () => ipcRenderer.invoke('agent:status'),
    configure: (input: unknown) => ipcRenderer.invoke('agent:configure', input),
    list: (input: unknown) => ipcRenderer.invoke('agent:list', input),
    create: () => ipcRenderer.invoke('agent:create'),
    history: (input: unknown) => ipcRenderer.invoke('agent:history', input),
    remove: (input: unknown) => ipcRenderer.invoke('agent:remove', input),
    submit: (input: unknown) => ipcRenderer.invoke('agent:submit', input),
    stop: (input: unknown) => ipcRenderer.invoke('agent:stop', input),
    openReference: (input: unknown) => ipcRenderer.invoke('agent:openReference', input),
    onRun: (listener: (event: unknown) => void) => subscribe('agent:run', listener),
  }),
  files: Object.freeze({
    pickUpload: (input: unknown) => ipcRenderer.invoke('files:pickUpload', input),
    retryUpload: (input: unknown) => ipcRenderer.invoke('files:retryUpload', input),
    cancelUpload: (uploadId: unknown) => ipcRenderer.invoke('files:cancelUpload', uploadId),
    onUpload: (listener: (event: unknown) => void) => subscribe('files:upload', listener),
    readMetadata: (input: unknown) => ipcRenderer.invoke('files:readMetadata', input),
    listStickerPacks: (input: unknown) => ipcRenderer.invoke('files:listStickerPacks', input),
    readImage: (input: unknown) => ipcRenderer.invoke('files:readImage', input),
    readVideo: (input: unknown) => ipcRenderer.invoke('files:readVideo', input),
    saveFile: (input: unknown) => ipcRenderer.invoke('files:saveFile', input),
    cancelOperation: (operationId: unknown) => ipcRenderer.invoke('files:cancelOperation', operationId),
  }),
  minimize: () => ipcRenderer.invoke('desktop:minimize'),
  toggleMaximize: () => ipcRenderer.invoke('desktop:toggleMaximize'),
  close: () => ipcRenderer.invoke('desktop:close'),
}));
