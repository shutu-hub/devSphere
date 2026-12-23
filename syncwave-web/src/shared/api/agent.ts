export type AgentSourceSelection = { roomId: string; sequences: number[] };
export type AgentReference = { id: string; roomId: string; sequence: number; messageId: string };
export type AgentStatus = { runtimeReady: boolean; model: string | null };
export type AgentThread = { id: string; title: string; updatedAt: number };
export type AgentMessage = { id: string; role: 'user' | 'assistant'; text: string };
export type AgentRunEvent = { threadId: string; runId: string; seq: number } & (
  | { type: 'started' }
  | { type: 'delta'; text: string }
  | { type: 'tool'; state: 'reading' | 'ready' | 'denied' }
  | { type: 'completed'; references: AgentReference[]; answer?: string }
  | { type: 'cancelled' }
  | { type: 'failed'; message: string }
);
export type AgentResult<T> = { ok: true; data: T } | { ok: false; error: { code: string; message: string } };

export type AgentApi = {
  status(): Promise<AgentResult<AgentStatus>>;
  configure(input: { key: string; model: string }): Promise<AgentResult<AgentStatus>>;
  list(input: { cursor: string | null }): Promise<AgentResult<{ threads: AgentThread[]; nextCursor: string | null }>>;
  create(): Promise<AgentResult<AgentThread>>;
  history(input: { threadId: string; cursor: string | null }): Promise<AgentResult<{ messages: AgentMessage[]; nextCursor: string | null }>>;
  remove(input: { threadId: string }): Promise<AgentResult<null>>;
  submit(input: { threadId: string; runId: string; text: string; source?: AgentSourceSelection }): Promise<AgentResult<null>>;
  stop(input: { threadId: string; runId: string }): Promise<AgentResult<null>>;
  openReference(input: { runId: string; referenceId: string }): Promise<AgentResult<AgentReference>>;
  onRun(listener: (event: AgentRunEvent) => void): () => void;
};
