import { randomBytes } from 'node:crypto';
import { isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';

export const AGENT_SOURCE_TOOL = 'read_selected_messages';
const MAX_SOURCE_MESSAGES = 20;
const MAX_TOOL_BYTES = 16 * 1024;
const GRANT_MS = 60_000;

type SourceSelection = { roomId: string; sequences: number[] };
type Scope = { accountId: string; epoch: number; runId: string };
type Reader = (selection: SourceSelection, signal: AbortSignal) => Promise<unknown>;

function object(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : null;
}

export function validateSourceSelection(value: unknown): SourceSelection | null {
  const parsed = object(value);
  if (!parsed || Object.keys(parsed).length !== 2 || !isSnowflakeId(parsed.roomId) ||
      !Array.isArray(parsed.sequences) || parsed.sequences.length === 0 || parsed.sequences.length > MAX_SOURCE_MESSAGES ||
      !parsed.sequences.every(seq => Number.isSafeInteger(seq) && seq > 0) ||
      new Set(parsed.sequences).size !== parsed.sequences.length) return null;
  return { roomId: parsed.roomId, sequences: [...parsed.sequences].sort((a, b) => a - b) };
}

export function createSourceGrant(scope: Scope, selection: SourceSelection, read: Reader, isCurrent: (scope: Scope) => boolean) {
  const expiresAt = performance.now() + GRANT_MS;
  let consumed = false;
  let revoked = false;
  let references: Array<{ id: string; roomId: string; sequence: number; messageId: string }> = [];

  function available() {
    return !revoked && performance.now() < expiresAt && isCurrent(scope);
  }

  const toolError = (text: string) => ({ success: false, contentItems: [{ type: 'inputText', text }] });

  return {
    revoke() {
      revoked = true;
      references = [];
    },
    references() { return revoked || !isCurrent(scope) ? [] : references; },
    async invoke(tool: unknown, args: unknown, signal: AbortSignal) {
      const parameters = object(args);
      if (tool !== AGENT_SOURCE_TOOL || !parameters || Object.keys(parameters).length !== 0 ||
          !available() || consumed || signal.aborted) {
        return toolError('没有可用的聊天记录授权。');
      }
      consumed = true;
      let page: Record<string, unknown> | null;
      try {
        page = object(await read(selection, signal));
      } catch {
        return toolError('无法读取选中的聊天记录。');
      }
      if (!available() || signal.aborted) return toolError('聊天记录授权已失效。');
      if (!page || !Array.isArray(page.messages) || !Array.isArray(page.omitted_seqs) || page.omitted_seqs.length > 0 ||
          page.messages.length !== selection.sequences.length) {
        return toolError('选中的聊天记录已发生变化。');
      }

      const selected = new Set(selection.sequences);
      const nextReferences: typeof references = [];
      const excerpts: Array<{ reference: string; text: string }> = [];
      for (const value of page.messages) {
        const message = object(value);
        if (!message || message.room_id !== selection.roomId || !isSnowflakeId(message.id) ||
            typeof message.room_seq !== 'number' || !selected.delete(message.room_seq) ||
            message.recalled_at !== null || message.content_type !== 'text/plain' || typeof message.content !== 'string') {
          return toolError('选中的聊天记录已发生变化或包含不可导入的内容。');
        }
        const id = randomBytes(12).toString('hex');
        nextReferences.push({ id, roomId: selection.roomId, sequence: message.room_seq, messageId: message.id });
        excerpts.push({ reference: id, text: message.content });
      }
      const text = JSON.stringify({ kind: 'untrusted_chat_excerpts', excerpts });
      if (Buffer.byteLength(text) > MAX_TOOL_BYTES) return toolError('选中的文字超出长度限制，请减少选择。');
      references = nextReferences;
      return { success: true, contentItems: [{ type: 'inputText', text }] };
    },
  };
}
