import { BrowserWindow, clipboard, ipcMain, session, type IpcMainEvent, type WebContents } from 'electron';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import WebSocket from 'ws';

const subprotocol = 'syncwave.dictation.v1';
const maxAudioFrame = 3200;
const maxQueuedBytes = 16_000;
const maxTextBytes = 48_000;

type Source = { token: string; epoch: number; audioBusy: boolean };
type Owner = { contents: WebContents; id: string; notify?: (message: Record<string, unknown>) => void };
type Phase = 'connecting' | 'recording' | 'finishing';
type Run = {
  owner: Owner;
  epoch: number;
  capture: BrowserWindow;
  socket: WebSocket;
  loaded: boolean;
  ready: boolean;
  captureStarted: boolean;
  flushed: boolean;
  phase: Phase;
  revision: number;
  timer: ReturnType<typeof setTimeout>;
};
type Copy = {
  owner: Owner;
  epoch: number;
  text: string;
  timer: ReturnType<typeof setTimeout>;
};

export function dictationEndpoint(input: string | undefined): string | undefined {
  if (!input) return undefined;
  const target = new URL(input);
  const loopback = ['127.0.0.1', '[::1]', 'localhost'].includes(target.hostname);
  if ((target.protocol !== 'wss:' && !(target.protocol === 'ws:' && loopback))
    || target.pathname !== '/v1/dictation/live' || target.search || target.hash
    || target.username || target.password) throw new Error('Invalid dictation endpoint');
  return target.href;
}

export class DictationSession {
  private current?: Run;
  private output?: Copy;
  private readonly captureUrl: string;

  constructor(
    private readonly endpoint: string | undefined,
    private readonly scope: () => Source | undefined,
    rendererPath: string,
    developmentUrl: string | undefined,
  ) {
    this.captureUrl = developmentUrl
      ? new URL('/dictation/capture.html', developmentUrl).href
      : pathToFileURL(path.join(path.dirname(rendererPath), 'dictation/capture.html')).href;
    ipcMain.on('dictation:capture:signal', (event, signal: unknown) => this.captureSignal(event, signal));
    ipcMain.on('dictation:capture:frame', (event, audio: unknown) => this.frame(event, audio));
  }

  get available() { return Boolean(this.endpoint); }
  get inProgress() { return Boolean(this.current); }

  start(owner: Owner): string | null {
    if (!this.endpoint) return 'unavailable';
    const scope = this.scope();
    if (!scope) return 'unauthorized';
    if (scope.audioBusy) return 'mic_busy';
    if (this.current) return 'session_busy';
    this.clearCopy();
    const partition = session.fromPartition('syncwave-dictation-capture');
    const capture = new BrowserWindow({
      show: false, focusable: false,
      webPreferences: {
        session: partition, preload: path.join(__dirname, 'dictation-capture-preload.cjs'),
        sandbox: true, contextIsolation: true, nodeIntegration: false, webSecurity: true,
        backgroundThrottling: false, autoplayPolicy: 'no-user-gesture-required',
      },
    });
    const contents = capture.webContents;
    const allowed = (sender: WebContents | null, origin: string | undefined) =>
      sender === contents && origin === this.captureUrl && this.current?.capture === capture
      && this.current.captureStarted && this.current.phase !== 'finishing' && this.valid(this.current);
    partition.setPermissionRequestHandler((sender, permission, allow, details) => {
      allow(permission === 'media' && details.isMainFrame === true
        && 'mediaTypes' in details && details.mediaTypes?.length === 1 && details.mediaTypes[0] === 'audio'
        && allowed(sender, details.requestingUrl));
    });
    partition.setPermissionCheckHandler((sender, permission, _origin, details) =>
      permission === 'media' && details.mediaType === 'audio' && details.isMainFrame === true
      && !details.embeddingOrigin && allowed(sender, details.requestingUrl));
    contents.setWindowOpenHandler(() => ({ action: 'deny' }));
    contents.on('will-navigate', event => event.preventDefault());
    contents.on('will-redirect', event => event.preventDefault());
    contents.on('will-attach-webview', event => event.preventDefault());
    const socket = new WebSocket(this.endpoint, subprotocol, {
      headers: { Authorization: `Bearer ${scope.token}` },
      handshakeTimeout: 3500, maxPayload: maxTextBytes + 1024, followRedirects: false,
    });
    const run: Run = {
      owner, epoch: scope.epoch, capture, socket, ready: false, captureStarted: false, flushed: false,
      loaded: false, phase: 'connecting', revision: 0,
      timer: setTimeout(() => this.fail(run, 'start_timeout'), 6000),
    };
    this.current = run;
    capture.once('closed', () => this.fail(run, 'capture_failed'));
    contents.once('render-process-gone', () => this.fail(run, 'capture_failed'));
    socket.once('error', () => this.fail(run, 'disconnected'));
    socket.once('close', () => this.fail(run, 'disconnected'));
    socket.once('unexpected-response', (_request, response) => {
      response.resume();
      this.fail(run, response.statusCode === 401 ? 'unauthorized' : response.statusCode === 429 ? 'rate_limited' : 'unavailable');
    });
    socket.on('message', (data, binary) => {
      if (!this.valid(run)) return;
      if (binary || !Buffer.isBuffer(data)) return this.fail(run, 'invalid_response');
      try {
        const event: unknown = JSON.parse(data.toString('utf8'));
        this.receive(run, event);
      } catch {
        this.fail(run, 'invalid_response');
      }
    });
    this.emit(owner, { type: 'phase', phase: 'connecting' });
    void capture.loadURL(this.captureUrl).catch(() => this.fail(run, 'capture_failed'));
    return null;
  }

  stop(owner: Owner) {
    const run = this.owned(owner);
    if (!run || run.phase === 'finishing') return;
    if (!run.captureStarted) return this.end(run, { type: 'cancelled' });
    run.phase = 'finishing';
    this.emit(owner, { type: 'phase', phase: run.phase });
    clearTimeout(run.timer);
    run.timer = setTimeout(() => this.fail(run, 'final_timeout'), 5500);
    run.capture.webContents.send('dictation:capture:command', 'stop');
  }

  cancel(owner?: Owner) {
    if (!owner || this.matches(this.output?.owner, owner)) this.clearCopy();
    const run = owner ? this.owned(owner) : this.current;
    if (run) this.end(run, { type: 'cancelled' });
  }

  copy(owner: Owner) {
    const output = this.output;
    if (!output || !this.matches(output.owner, owner) || this.scope()?.epoch !== output.epoch) return false;
    clipboard.writeText(output.text);
    this.clearCopy();
    return true;
  }

  private owned(owner: Owner) {
    const run = this.current;
    return run && this.matches(run.owner, owner) ? run : undefined;
  }

  private matches(left: Owner | undefined, right: Owner) {
    return left?.id === right.id && left.contents === right.contents;
  }

  private valid(run: Run) {
    return this.current === run && this.scope()?.epoch === run.epoch;
  }

  private trustedCapture(event: IpcMainEvent) {
    const run = this.current;
    if (!run || !this.valid(run) || run.capture.isDestroyed()) return;
    const contents = run.capture.webContents;
    if (event.sender === contents && event.senderFrame === contents.mainFrame
      && event.senderFrame.url === this.captureUrl) return run;
  }

  private captureSignal(event: IpcMainEvent, signal: unknown) {
    const run = this.trustedCapture(event);
    if (!run) return;
    if (signal === 'loaded' && !run.loaded) {
      run.loaded = true;
      this.armCapture(run);
    } else if (signal === 'recording' && run.phase === 'connecting' && run.captureStarted) {
      clearTimeout(run.timer);
      run.phase = 'recording';
      this.emit(run.owner, { type: 'phase', phase: run.phase });
      run.timer = setTimeout(() => this.stop(run.owner), 295_000);
    } else if (signal === 'flushed' && run.phase === 'finishing' && !run.flushed) {
      run.flushed = true;
      if (!this.send(run, JSON.stringify({ type: 'stop' }))) return;
      run.capture.webContents.send('dictation:capture:command', 'cancel');
    } else if (signal === 'mic_denied' || signal === 'capture_failed' || signal === 'capture_backpressure' || signal === 'device_lost') {
      this.fail(run, signal);
    }
  }

  private frame(event: IpcMainEvent, audio: unknown) {
    const run = this.trustedCapture(event);
    if (!run || !run.ready || !run.captureStarted || run.flushed) return;
    if (!(audio instanceof ArrayBuffer) || !audio.byteLength || audio.byteLength > maxAudioFrame || audio.byteLength % 2) {
      return this.fail(run, 'invalid_audio');
    }
    this.send(run, Buffer.from(audio), () => {
      if (this.current === run && !run.capture.isDestroyed()) run.capture.webContents.send('dictation:capture:command', 'ack');
    });
  }

  private send(run: Run, value: Buffer | string, complete?: () => void) {
    if (run.socket.readyState !== WebSocket.OPEN || run.socket.bufferedAmount + value.length > maxQueuedBytes) {
      this.fail(run, 'disconnected');
      return false;
    }
    run.socket.send(value, error => {
      if (error) this.fail(run, 'disconnected');
      else complete?.();
    });
    return true;
  }

  private armCapture(run: Run) {
    if (run.ready && run.loaded && !run.captureStarted) {
      run.captureStarted = true;
      run.capture.webContents.send('dictation:capture:command', 'start');
    }
  }

  private receive(run: Run, message: unknown) {
    if (!message || typeof message !== 'object' || !('type' in message)) return this.fail(run, 'invalid_response');
    if (message.type === 'ready' && !run.ready) {
      run.ready = true;
      this.armCapture(run);
      return;
    }
    if (message.type === 'error' && 'code' in message && typeof message.code === 'string' && /^[a-z_]{1,40}$/.test(message.code)) {
      return this.fail(run, message.code);
    }
    if (!run.ready || !('text' in message) || typeof message.text !== 'string' || Buffer.byteLength(message.text) > maxTextBytes) {
      return this.fail(run, 'invalid_response');
    }
    if (message.type === 'partial' && 'revision' in message && typeof message.revision === 'number'
      && Number.isSafeInteger(message.revision) && message.revision > run.revision) {
      run.revision = message.revision;
      this.emit(run.owner, { type: 'partial', text: message.text });
    } else if (message.type === 'final' && run.flushed && message.text.trim()) {
      this.output = { owner: run.owner, epoch: run.epoch, text: message.text, timer: setTimeout(() => this.clearCopy(), 30_000) };
      this.end(run, { type: 'final', text: message.text });
    } else {
      this.fail(run, 'invalid_response');
    }
  }

  private fail(run: Run, code: string) {
    if (this.current === run) this.end(run, { type: 'error', code });
  }

  private end(run: Run, result: Record<string, unknown>) {
    if (this.current !== run) return;
    this.current = undefined;
    clearTimeout(run.timer);
    run.socket.terminate();
    if (!run.capture.isDestroyed()) run.capture.destroy();
    if (this.scope()?.epoch === run.epoch) this.emit(run.owner, result);
  }

  private clearCopy() {
    if (this.output) clearTimeout(this.output.timer);
    this.output = undefined;
  }

  private emit(owner: Owner, message: Record<string, unknown>) {
    if (owner.notify) return owner.notify(message);
    if (!owner.contents.isDestroyed()) owner.contents.send('dictation:update', { id: owner.id, ...message });
  }
}
