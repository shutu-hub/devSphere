import { BrowserWindow, Menu, Tray, app, ipcMain, screen, type IpcMainInvokeEvent } from 'electron';
import { randomUUID } from 'node:crypto';
import { mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { DictationHotkey, type HotkeyEvent } from './dictation-hotkey';
import { DictationSession } from './dictation-session';
import {
  defaultDictationPreferences, readDictationPreferences, type DictationPreferences,
} from '../src/shared/lib/dictation-preferences';

type GlobalRun = {
  target: number;
  id: string;
  window: BrowserWindow;
  released: boolean;
  mode: DictationPreferences['mode'];
  final?: string;
  state: Record<string, unknown>;
  timer?: ReturnType<typeof setTimeout>;
};

export class DictationDesktop {
  private account?: string;
  private wanted = defaultDictationPreferences;
  private binding = false;
  private pending = false;
  private local?: number;
  private tray?: Tray;
  private global?: GlobalRun;
  private readonly native: DictationHotkey;
  private readonly overlayUrl: string;

  constructor(private readonly options: {
    session: DictationSession;
    trustedUrl: string;
    binary: string;
    owner: () => BrowserWindow | null;
    scope: () => string | undefined;
  }) {
    this.overlayUrl = `${options.trustedUrl}#/dictation-overlay`;
    this.native = new DictationHotkey(options.binary, event => this.onHotkey(event));
    ipcMain.handle('dictation:overlay:action', (event: IpcMainInvokeEvent, action: unknown) => {
      const run = this.global;
      if (!run || event.sender !== run.window.webContents || event.senderFrame !== event.sender.mainFrame
        || event.senderFrame?.url !== this.overlayUrl) throw new Error('Untrusted dictation overlay');
      const owner = this.owner(run);
      if (action === 'stop') this.options.session.stop(owner);
      if (action === 'cancel') this.closeGlobal();
      if (action === 'copy' && this.options.session.copy(owner)) this.closeGlobal();
      if (action === 'read') return run.state;
    });
  }

  get keepOpen() { return this.binding && Boolean(this.options.scope()); }
  get preferences() { return this.wanted; }

  syncAccount() {
    const account = this.options.scope();
    if (account === this.account) return;
    this.close();
    this.account = account;
    this.wanted = defaultDictationPreferences;
    if (!account) return;
    try {
      this.wanted = readDictationPreferences(JSON.parse(readFileSync(this.settingsFile(account), 'utf8')))
        ?? defaultDictationPreferences;
    } catch { /* absent or incomplete settings use defaults */ }
    void this.apply(this.wanted, false);
  }

  async save(value: unknown) {
    this.syncAccount();
    if (this.options.session.inProgress) return 'session_busy';
    const preferences = readDictationPreferences(value);
    if (!preferences) return 'invalid_shortcut';
    return this.apply(preferences, true);
  }

  private settingsFile(account: string) {
    return path.join(app.getPath('userData'), 'dictation', `${account}.json`);
  }

  private persist(account: string, value: DictationPreferences) {
    const file = this.settingsFile(account);
    const temporary = `${file}.${randomUUID()}.tmp`;
    try {
      mkdirSync(path.dirname(file), { recursive: true });
      writeFileSync(temporary, JSON.stringify(value), { mode: 0o600, flag: 'wx' });
      renameSync(temporary, file);
      return true;
    } catch {
      return false;
    } finally {
      try { rmSync(temporary, { force: true }); } catch { /* settings remain authoritative */ }
    }
  }

  private async apply(preferences: DictationPreferences, persist: boolean) {
    const account = this.account;
    if (!account || !this.options.session.available) return 'unavailable';
    if (this.pending) return 'settings_busy';
    this.pending = true;
    try {
      const ok = await this.native.replace(preferences, () => this.account === account
        && this.options.scope() === account && (!persist || this.persist(account, preferences)));
      if (!ok || this.account !== account) return 'shortcut_unavailable';
      this.wanted = preferences;
      this.binding = preferences.global;
      this.updateTray();
      this.publishPreferences();
      return null;
    } finally {
      this.pending = false;
    }
  }

  close() {
    this.closeGlobal();
    this.local = undefined;
    this.binding = false;
    this.native.close();
    this.updateTray();
  }

  clearActive() {
    if (this.local) this.native.send({ operation: 'clear', target: this.local });
    this.local = undefined;
    this.closeGlobal();
  }

  private publishPreferences() {
    const owner = this.options.owner();
    if (owner && !owner.isDestroyed()) {
      owner.webContents.send('dictation:preferences', {
        preferences: this.wanted, registered: this.binding,
      });
    }
  }

  status() {
    this.syncAccount();
    return { preferences: this.wanted, registered: this.binding };
  }

  private updateTray() {
    if (!this.keepOpen) {
      this.tray?.destroy();
      this.tray = undefined;
      return;
    }
    if (this.tray) return;
    this.tray = new Tray(path.join(__dirname, '../assets/icon.ico'));
    this.tray.setToolTip('同频');
    const restore = () => {
      const owner = this.options.owner();
      if (!owner || owner.isDestroyed()) return;
      owner.show();
      owner.focus();
    };
    this.tray.on('double-click', restore);
    this.tray.setContextMenu(Menu.buildFromTemplate([
      { label: '打开同频', click: restore },
      { label: '退出同频', click: () => { this.close(); app.quit(); } },
    ]));
  }

  private onHotkey(event: HotkeyEvent | null) {
    if (!event) {
      this.closeGlobal();
      this.local = undefined;
      this.binding = false;
      this.updateTray();
      this.publishPreferences();
      return;
    }
    if (!this.binding || !this.options.scope()) return;
    const primary = this.options.owner();
    if (event.type === 'trigger' && primary?.isFocused()) {
      this.local = event.target;
      primary.webContents.send('dictation:hotkey', 'press');
      return;
    }
    if (this.local === event.target) {
      if (event.type === 'press' || event.type === 'release' || event.type === 'cancel') {
        primary?.webContents.send('dictation:hotkey', event.type);
      }
      if (event.type === 'cancel' || (event.type === 'release' && this.wanted.mode === 'hold')) this.releaseLocal();
      return;
    }
    if (event.type === 'trigger') return this.openGlobal(event);
    const run = this.global;
    if (!run || event.target !== run.target) return;
    if (event.type === 'cancel') return this.closeGlobal();
    if (event.type === 'press') {
      run.released = false;
      if (run.mode === 'toggle') this.options.session.stop(this.owner(run));
    } else if (event.type === 'release') {
      run.released = true;
      if (run.mode === 'hold') this.options.session.stop(this.owner(run));
      this.insert(run);
    } else if (event.type === 'insert') {
      if (event.result === 'inserted') return this.closeGlobal();
      this.showCopy(run, event.result === 'unknown');
    }
  }

  releaseLocal() {
    if (this.local) this.native.send({ operation: 'clear', target: this.local });
    this.local = undefined;
  }

  private openGlobal(event: Extract<HotkeyEvent, { type: 'trigger' }>) {
    this.closeGlobal();
    const point = event.point && Array.isArray(event.point) && event.point.length === 2
      ? screen.screenToDipPoint({ x: event.point[0], y: event.point[1] }) : screen.getCursorScreenPoint();
    const area = screen.getDisplayNearestPoint(point).workArea;
    const width = Math.min(480, area.width);
    const overlay = new BrowserWindow({
      x: area.x + Math.floor((area.width - width) / 2), y: Math.max(area.y, area.y + area.height - 222),
      width, height: 194, frame: false, resizable: false, focusable: false, skipTaskbar: true,
      alwaysOnTop: true, show: false, fullscreenable: false,
      webPreferences: {
        preload: path.join(__dirname, 'dictation-overlay-preload.cjs'), partition: 'syncwave-dictation-overlay',
        sandbox: true, contextIsolation: true, nodeIntegration: false, webSecurity: true,
      },
    });
    const run: GlobalRun = {
      target: event.target, id: randomUUID(), window: overlay, mode: this.wanted.mode, released: false,
      state: { type: 'phase', phase: 'connecting' },
    };
    this.global = run;
    const contents = overlay.webContents;
    contents.session.setPermissionRequestHandler((_sender, _permission, callback) => callback(false));
    contents.session.setPermissionCheckHandler(() => false);
    contents.setWindowOpenHandler(() => ({ action: 'deny' }));
    contents.on('will-navigate', e => e.preventDefault());
    contents.on('will-redirect', e => e.preventDefault());
    contents.on('will-attach-webview', e => e.preventDefault());
    contents.on('render-process-gone', () => { if (this.global === run) this.closeGlobal(); });
    overlay.once('ready-to-show', () => { if (this.global === run && !overlay.isDestroyed()) overlay.showInactive(); });
    void overlay.loadURL(this.overlayUrl).catch(() => { if (this.global === run) this.closeGlobal(); });
    const failure = event.allowed ? this.options.session.start(this.owner(run)) : 'protected_target';
    if (failure) this.update(run, { type: 'error', code: failure });
  }

  private owner(run: GlobalRun) {
    return { contents: run.window.webContents, id: run.id, notify: (event: Record<string, unknown>) => this.update(run, event) };
  }

  private update(run: GlobalRun, event: Record<string, unknown>) {
    if (this.global !== run) return;
    if (event.type === 'cancelled') return this.closeGlobal();
    if (event.type === 'final' && typeof event.text === 'string') {
      run.final = event.text;
      run.state.text = event.text;
      run.timer = setTimeout(() => this.showCopy(run, false), 1500);
      return this.insert(run);
    }
    if (event.type === 'partial') run.state = { ...run.state, text: event.text };
    else run.state = { ...run.state, ...event };
    run.window.webContents.send('dictation:overlay:update', run.state);
    if (event.type === 'error') {
      clearTimeout(run.timer);
      run.timer = setTimeout(() => { if (this.global === run) this.closeGlobal(); }, 8000);
    }
  }

  private insert(run: GlobalRun) {
    if (!run.final || !run.released) return;
    const text = run.final;
    run.final = undefined;
    clearTimeout(run.timer);
    if (!this.native.send({ operation: 'insert', target: run.target, text })) return this.showCopy(run, false);
    run.timer = setTimeout(() => this.showCopy(run, true), 1200);
  }

  private showCopy(run: GlobalRun, unknown: boolean) {
    if (this.global !== run) return;
    if (run.final) run.state.text = run.final;
    run.final = undefined;
    clearTimeout(run.timer);
    this.update(run, { type: 'copy', unknown });
    run.timer = setTimeout(() => { if (this.global === run) this.closeGlobal(); }, 25_000);
  }

  private closeGlobal() {
    const run = this.global;
    if (!run) return;
    this.global = undefined;
    clearTimeout(run.timer);
    this.native.send({ operation: 'clear', target: run.target });
    if (!run.window.isDestroyed()) {
      this.options.session.cancel(this.owner(run));
      run.window.destroy();
    }
  }
}
