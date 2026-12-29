import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createInterface } from 'node:readline';
import { shortcutText, type DictationPreferences } from '../src/shared/lib/dictation-preferences';

export type HotkeyEvent =
  | { type: 'trigger'; target: number; allowed: boolean; point: [number, number] | null }
  | { type: 'press' | 'release' | 'cancel'; target: number }
  | { type: 'insert'; target: number; result: 'inserted' | 'copy' | 'unknown' };

export class DictationHotkey {
  private process?: ChildProcessWithoutNullStreams;
  private sequence = 0;
  private current?: { id: number; shortcut: string };
  private waiters = new Map<number, (ok: boolean) => void>();

  constructor(private readonly binary: string, private readonly event: (event: HotkeyEvent | null) => void) {}

  private start() {
    if (this.process) return;
    const child = spawn(this.binary, [], { windowsHide: true, stdio: 'pipe' });
    this.process = child;
    child.stdin.on('error', () => this.close());
    child.once('error', () => this.close());
    child.once('exit', () => { if (this.process === child) this.close(); });
    child.stderr.resume();
    const reader = createInterface({ input: child.stdout, crlfDelay: Infinity });
    reader.on('line', line => {
      if (this.process !== child || line.length > 4096) return;
      try {
        const value = JSON.parse(line);
        if (value.type === 'binding' && Number.isSafeInteger(value.request) && typeof value.ok === 'boolean') {
          this.waiters.get(value.request)?.(value.ok);
        } else if (Number.isSafeInteger(value.target) && ['trigger', 'release', 'press', 'cancel', 'insert'].includes(value.type)) {
          this.event(value as HotkeyEvent);
        }
      } catch {
        this.close();
      }
    });
  }

  async replace(next: DictationPreferences, persist: () => boolean) {
    if (!next.global) {
      if (!persist()) return false;
      this.close();
      return true;
    }
    const shortcut = shortcutText(next);
    if (this.current?.shortcut === shortcut) return persist();
    this.start();
    const id = ++this.sequence;
    const modifiers = Number(next.alt) | Number(next.control) << 1 | Number(next.shift) << 2;
    const key = next.key === 'Space' ? 32 : next.key.startsWith('F')
      ? 111 + Number(next.key.slice(1)) : next.key.charCodeAt(next.key.length - 1);
    const bound = await new Promise<boolean>(resolve => {
      const timer = setTimeout(() => done(false), 1500);
      const done = (ok: boolean) => {
        clearTimeout(timer);
        this.waiters.delete(id);
        resolve(ok);
      };
      this.waiters.set(id, done);
      if (!this.send({ operation: 'bind', id, request: id, modifiers, key })) done(false);
    });
    if (!bound || !persist()) {
      this.send({ operation: 'unbind', id });
      return false;
    }
    const previous = this.current;
    this.current = { id, shortcut };
    if (previous) this.send({ operation: 'unbind', id: previous.id });
    return true;
  }

  send(command: object) {
    const input = this.process?.stdin;
    if (!input?.writable || input.writableLength > 64_000) return false;
    input.write(`${JSON.stringify(command)}\n`);
    return true;
  }

  close() {
    const child = this.process;
    this.process = undefined;
    this.current = undefined;
    for (const finish of this.waiters.values()) finish(false);
    if (child) {
      child.kill();
      this.event(null);
    }
  }
}
