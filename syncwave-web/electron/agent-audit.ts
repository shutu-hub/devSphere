import { appendFile, stat, writeFile } from 'node:fs/promises';

export type AgentAuditEntry =
  | { kind: 'run'; state: 'started' | 'completed' | 'cancelled' | 'failed' | 'reset' | 'stop_requested'; durationMs: number }
  | { kind: 'tool'; tool: 'read_selected_messages' | 'unsupported'; decision: 'allowed' | 'denied'; resultBytes: number; durationMs: number };

const MAX_BYTES = 256 * 1024;
const MAX_PENDING = 64;

export function createAgentAudit(file: string) {
  const pending: string[] = [];
  let writing: Promise<void> | undefined;
  let warned = false;

  async function flush() {
    try {
      while (pending.length > 0) {
        const data = pending.splice(0).join('');
        const size = await stat(file).then(value => value.size, error => {
          if (error.code === 'ENOENT') return 0;
          throw error;
        });
        if (size + Buffer.byteLength(data) <= MAX_BYTES) await appendFile(file, data);
        else await writeFile(file, data);
      }
    } catch {
      pending.length = 0;
      if (!warned) {
        warned = true;
        console.warn('Syncwave Agent local audit is unavailable.');
      }
    } finally {
      writing = undefined;
    }
  }

  return (entry: AgentAuditEntry) => {
    if (pending.length < MAX_PENDING) {
      const detail = entry.kind === 'run'
        ? { state: entry.state }
        : { tool: entry.tool, decision: entry.decision, resultBytes: entry.resultBytes };
      pending.push(JSON.stringify({ at: new Date().toISOString(), kind: entry.kind, ...detail,
        durationMs: Math.round(entry.durationMs) }) + '\n');
    }
    writing ??= flush();
    return writing;
  };
}
