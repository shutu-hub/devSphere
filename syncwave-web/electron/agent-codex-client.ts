import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { lstat, mkdir } from 'node:fs/promises';
import path from 'node:path';

export const CODEX_RUNTIME_NAME = 'codex-app-server-x86_64-pc-windows-msvc.exe';
export const CODEX_RUNTIME_SHA256 = '0b2fff4f7251cd133b451c667fe49f8e60d3d3f5f5b0b7493f128fa4869f68a1';
const MAX_LINE_BYTES = 2 * 1024 * 1024;
const MAX_REQUESTS = 20;
const MAX_TOOL_REQUESTS = 3;
const RPC_TIMEOUT_MS = 15000;

type RpcHandler = (method: string, params: unknown, signal: AbortSignal) => Promise<unknown>;
type PendingRequest = { resolve: (result: unknown) => void; reject: (error: Error) => void; timer: ReturnType<typeof setTimeout> };
type AccountLoginOutcome = 'ready' | 'failed' | 'closed' | 'timeout';

export async function verifyCodexRuntime(executable: string) {
  if (process.platform !== 'win32' || process.arch !== 'x64' || !path.isAbsolute(executable) ||
      path.basename(executable) !== CODEX_RUNTIME_NAME) return false;
  try {
    const file = await lstat(executable);
    if (!file.isFile() || file.size > 352 * 1024 * 1024) return false;
    const hash = createHash('sha256');
    for await (const bytes of createReadStream(executable)) hash.update(bytes);
    return hash.digest('hex') === CODEX_RUNTIME_SHA256;
  } catch {
    return false;
  }
}

export class CodexClient {
  private readonly child: ChildProcessWithoutNullStreams;
  private readonly onClosed: () => void;
  private readonly exited: Promise<void>;
  private readonly pending = new Map<number, PendingRequest>();
  private readonly tools = new Set<AbortController>();
  private buffer = Buffer.alloc(0);
  private nextId = 0;
  private closed = false;

  static async open({ executable, profile, key, onNotification, onClosed, handleTool }: {
    executable: string; profile: string; key?: string;
    onNotification: (method: string, params: unknown) => void;
    onClosed: () => void;
    handleTool: RpcHandler;
  }) {
    if (!await verifyCodexRuntime(executable)) throw new Error('agent_runtime_unavailable');
    const cwd = path.join(profile, 'workspace');
    await mkdir(cwd, { recursive: true });
    const env = Object.fromEntries(['SystemRoot', 'SystemDrive', 'TEMP', 'TMP', 'USERPROFILE', 'LOCALAPPDATA', 'APPDATA']
      .map(name => [name, process.env[name]]).filter(([, value]) => value !== undefined));
    const child = spawn(executable, [
      '--listen', 'stdio://', '--log-dir', path.join(profile, 'logs'),
      '-c', 'features.shell_tool=false', '-c', 'features.apply_patch_freeform=false',
      '-c', 'features.skill_mcp_dependency_install=false', '-c', 'web_search="disabled"',
      '-c', 'approval_policy="never"', '-c', 'sandbox_mode="read-only"',
      '-c', 'cli_auth_credentials_store="ephemeral"', '-c', 'analytics.enabled=false',
      '-c', 'model_provider="syncwave-openai"',
      '-c', 'model_providers.syncwave-openai.name="OpenAI"',
      '-c', 'model_providers.syncwave-openai.base_url="https://api.openai.com/v1"',
      '-c', 'model_providers.syncwave-openai.wire_api="responses"',
      '-c', 'model_providers.syncwave-openai.requires_openai_auth=true',
      '-c', 'model_providers.syncwave-openai.supports_websockets=false',
      '-c', 'model_providers.syncwave-openai.request_max_retries=0',
      '-c', 'model_providers.syncwave-openai.stream_max_retries=0',
      '-c', 'model_providers.syncwave-openai.stream_idle_timeout_ms=60000',
    ], {
      cwd, env: { ...env, CODEX_HOME: profile, RUST_LOG: 'error' },
      stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true,
    });
    let finishLogin: ((outcome: AccountLoginOutcome) => void) | undefined;
    const login = key ? new Promise<AccountLoginOutcome>(resolve => { finishLogin = resolve; }) : null;
    const client = new CodexClient(child, (method, params) => {
      if (method === 'account/login/completed') {
        const success = params && typeof params === 'object' && 'success' in params && params.success === true;
        finishLogin?.(success ? 'ready' : 'failed');
      }
      onNotification(method, params);
    }, () => {
      finishLogin?.('closed');
      onClosed();
    }, handleTool);
    try {
      await client.request('initialize', {
        clientInfo: { name: 'syncwave', title: 'Syncwave', version: '0.1.0' },
        capabilities: { experimentalApi: true },
      });
      client.write({ method: 'initialized' });
      if (key && login) {
        const timer = setTimeout(() => finishLogin?.('timeout'), RPC_TIMEOUT_MS);
        try {
          // The App Server acknowledges login before refreshing account policies.
          await client.request('account/login/start', { type: 'apiKey', apiKey: key });
          const outcome = await login;
          if (outcome === 'timeout') throw new Error('agent_runtime_timeout');
          if (outcome === 'closed') throw new Error('agent_runtime_closed');
          if (outcome !== 'ready') throw new Error('agent_runtime_request_failed');
        } finally {
          clearTimeout(timer);
        }
      }
      return client;
    } catch (error) {
      await client.close();
      throw error;
    }
  }

  private constructor(child: ChildProcessWithoutNullStreams, onNotification: (method: string, params: unknown) => void,
    onClosed: () => void, handleTool: RpcHandler) {
    this.child = child;
    this.onClosed = onClosed;
    this.exited = new Promise(resolve => child.once('close', () => resolve()));
    child.once('error', () => this.finish('agent_runtime_unavailable'));
    child.once('exit', () => this.finish('agent_runtime_closed'));
    child.stdin.on('error', () => this.close());
    // Upstream diagnostics are never forwarded to Renderer or application logs.
    child.stderr.resume();
    child.stdout.on('data', (chunk: Buffer) => {
      this.buffer = Buffer.concat([this.buffer, chunk]);
      let newline = this.buffer.indexOf(10);
      while (newline >= 0) {
        const line = this.buffer.subarray(0, newline);
        this.buffer = this.buffer.subarray(newline + 1);
        if (line.length > MAX_LINE_BYTES) return this.close();
        let frame;
        try { frame = JSON.parse(line.toString('utf8')); } catch { return this.close(); }
        if (!frame || typeof frame !== 'object' || Array.isArray(frame)) return this.close();
        if (typeof frame.method === 'string') {
          if (typeof frame.id === 'string' || typeof frame.id === 'number') {
            void this.respond(frame.id, frame.method, frame.params, handleTool);
          } else {
            onNotification(frame.method, frame.params);
          }
        } else if (typeof frame.id === 'number') {
          const request = this.pending.get(frame.id);
          if (request) {
            clearTimeout(request.timer);
            this.pending.delete(frame.id);
            if (Object.hasOwn(frame, 'result')) request.resolve(frame.result);
            else request.reject(new Error('agent_runtime_request_failed'));
          }
        }
        newline = this.buffer.indexOf(10);
      }
      if (this.buffer.length > MAX_LINE_BYTES) this.close();
    });
  }

  async request(method: string, params: unknown, timeout = RPC_TIMEOUT_MS): Promise<unknown> {
    if (this.closed) throw new Error('agent_runtime_closed');
    if (this.pending.size >= MAX_REQUESTS) throw new Error('agent_runtime_busy');
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error('agent_runtime_timeout'));
      }, timeout);
      this.pending.set(id, { resolve, reject, timer });
      try {
        this.write({ id, method, params });
      } catch (error) {
        this.pending.delete(id);
        clearTimeout(timer);
        reject(error);
      }
    });
  }

  private async respond(id: string | number, method: string, params: unknown, handleTool: RpcHandler) {
    try {
      if (method !== 'item/tool/call' || this.tools.size >= MAX_TOOL_REQUESTS) {
        if (!this.closed) this.write({ id, error: { code: -32601, message: 'Unsupported agent action' } });
        return;
      }
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), 7000);
      this.tools.add(controller);
      try {
        const result = await handleTool(method, params, controller.signal);
        if (!this.closed) this.write({ id, result });
      } finally {
        this.tools.delete(controller);
        clearTimeout(timer);
      }
    } catch {
      if (this.closed) return;
      try { this.write({ id, error: { code: -32603, message: 'Agent tool unavailable' } }); }
      catch { this.close(); }
    }
  }

  private write(frame: unknown) {
    const line = `${JSON.stringify(frame)}\n`;
    if (this.closed || Buffer.byteLength(line) > MAX_LINE_BYTES || this.child.stdin.writableLength > MAX_LINE_BYTES) {
      throw new Error('agent_runtime_backpressure');
    }
    this.child.stdin.write(line);
  }

  private finish(message: string) {
    if (this.closed) return;
    this.closed = true;
    this.buffer = Buffer.alloc(0);
    for (const request of this.pending.values()) {
      clearTimeout(request.timer);
      request.reject(new Error(message));
    }
    this.pending.clear();
    for (const tool of this.tools) tool.abort();
    this.tools.clear();
    this.onClosed();
  }

  close() {
    if (!this.closed) {
      this.finish('agent_runtime_closed');
      this.child.stdin.end();
      const timer = setTimeout(() => this.child.kill(), 2000);
      void this.exited.then(() => clearTimeout(timer));
      timer.unref();
    }
    return this.exited;
  }
}
