import { randomUUID } from 'node:crypto';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import type { AgentMessage, AgentThread } from '../src/shared/api/agent';

const THREAD_PAGE = 20;
const TURN_PAGE = 8;
type Turn = { seq: number; runId: string; question: string; answer: string };

export class AgentConversations {
  private readonly db: DatabaseSync;

  constructor(directory: string) {
    mkdirSync(directory, { recursive: true });
    const db = new DatabaseSync(path.join(directory, 'conversations.sqlite3'));
    try {
      db.exec(`
        PRAGMA secure_delete = ON;
        CREATE TABLE IF NOT EXISTS threads (
          id TEXT PRIMARY KEY,
          title TEXT NOT NULL,
          updated_at INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX IF NOT EXISTS threads_updated ON threads(updated_at DESC, id DESC);
        CREATE TABLE IF NOT EXISTS turns (
          seq INTEGER PRIMARY KEY,
          thread_id TEXT NOT NULL,
          run_id TEXT UNIQUE NOT NULL,
          fingerprint TEXT NOT NULL,
          question TEXT,
          answer TEXT
        ) STRICT;
        CREATE INDEX IF NOT EXISTS turns_thread ON turns(thread_id, seq DESC);
      `);
    } catch (error) {
      db.close();
      throw error;
    }
    this.db = db;
  }

  close() { this.db.close(); }

  private transaction(work: () => void) {
    this.db.exec('BEGIN');
    try {
      work();
      this.db.exec('COMMIT');
    } catch (error) {
      this.db.exec('ROLLBACK');
      throw error;
    }
  }

  list(cursor: string | null) {
    const position = cursor === null ? null : /^(\d{1,15})\.([a-f0-9-]{36})$/.exec(cursor);
    if (cursor !== null && !position) throw new Error('agent_invalid_input');
    const before = position ? 'WHERE (updated_at, id) < (?, ?)' : '';
    const args = position ? [Number(position[1]), position[2], THREAD_PAGE + 1] : [THREAD_PAGE + 1];
    const threads = this.db.prepare(`
      SELECT id, title, updated_at AS updatedAt FROM threads
      ${before} ORDER BY updated_at DESC, id DESC LIMIT ?
    `).all(...args) as AgentThread[];
    const hasMore = threads.length > THREAD_PAGE;
    if (hasMore) threads.pop();
    const last = threads.at(-1);
    return { threads, nextCursor: hasMore && last ? `${last.updatedAt}.${last.id}` : null };
  }

  create(): AgentThread {
    const entry = { id: randomUUID(), title: '', updatedAt: Date.now() };
    this.db.prepare('INSERT INTO threads VALUES (?, ?, ?)').run(entry.id, entry.title, entry.updatedAt);
    return entry;
  }

  requireThread(id: string) {
    if (!this.db.prepare('SELECT 1 FROM threads WHERE id = ?').get(id)) {
      throw new Error('agent_invalid_input');
    }
  }

  private readTurns(threadId: string, before: number | null) {
    const clause = before === null ? '' : 'AND seq < ?';
    const args = before === null ? [threadId, TURN_PAGE + 1] : [threadId, before, TURN_PAGE + 1];
    return this.db.prepare(`
      SELECT seq, run_id AS runId, question, answer FROM turns
      WHERE thread_id = ? AND answer IS NOT NULL ${clause}
      ORDER BY seq DESC LIMIT ?
    `).all(...args) as Turn[];
  }

  history(threadId: string, cursor: string | null) {
    this.requireThread(threadId);
    if (cursor !== null && (!/^[1-9]\d{0,15}$/.test(cursor) || !Number.isSafeInteger(Number(cursor)))) {
      throw new Error('agent_invalid_input');
    }
    const turns = this.readTurns(threadId, cursor === null ? null : Number(cursor));
    const hasMore = turns.length > TURN_PAGE;
    const page = turns.slice(0, TURN_PAGE);
    const last = page.at(-1);
    const messages = page.reverse().flatMap(({ runId, question, answer }): AgentMessage[] => [
      { id: `${runId}-user`, role: 'user', text: question },
      { id: `${runId}-assistant`, role: 'assistant', text: answer },
    ]);
    return { messages, nextCursor: hasMore && last ? String(last.seq) : null };
  }

  remove(threadId: string) {
    this.requireThread(threadId);
    this.transaction(() => {
      this.db.prepare('DELETE FROM turns WHERE thread_id = ?').run(threadId);
      this.db.prepare('DELETE FROM threads WHERE id = ?').run(threadId);
    });
  }

  fingerprint(runId: string) {
    const row = this.db.prepare('SELECT fingerprint FROM turns WHERE run_id = ?').get(runId);
    return row?.fingerprint as string | undefined;
  }

  begin(threadId: string, runId: string, fingerprint: string) {
    this.db.prepare('INSERT INTO turns(thread_id, run_id, fingerprint) VALUES (?, ?, ?)')
      .run(threadId, runId, fingerprint);
  }

  finish(threadId: string, runId: string, question: string, answer: string) {
    this.transaction(() => {
      const written = this.db.prepare(`
        UPDATE turns SET question = ?, answer = ?
        WHERE thread_id = ? AND run_id = ? AND answer IS NULL
      `).run(question, answer, threadId, runId);
      if (written.changes !== 1) throw new Error('agent_conversation_write_failed');
      const title = question.slice(0, 120);
      this.db.prepare(`
        UPDATE threads SET title = CASE WHEN title = '' THEN ? ELSE title END, updated_at = ?
        WHERE id = ?
      `).run(title, Date.now(), threadId);
    });
  }
}
