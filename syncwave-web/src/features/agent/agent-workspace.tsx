import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query';
import { List, Plus, Settings2, Square } from 'lucide-react';
import { useNavigate } from 'react-router-dom';
import { desktop } from '../../shared/api/desktop';
import type { AgentMessage, AgentReference, AgentResult, AgentRunEvent, AgentSourceSelection, AgentThread } from '../../shared/api/agent';
import { createClientMsgId } from '../../shared/lib/random-id';
import { Alert, AlertDescription } from '../../shared/ui/alert';
import { Bubble, BubbleContent } from '../../shared/ui/bubble';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '../../shared/ui/dialog';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { Message, MessageContent } from '../../shared/ui/message';
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from '../../shared/ui/sheet';
import { Textarea } from '../../shared/ui/textarea';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { chatSession } from '../chat/session-runtime';
import { AgentSourceDialog } from './source-dialog';

type Run = {
  id: string; seq: number; text: string; answer: string; source: boolean; status: 'running' | 'completed' | 'cancelled' | 'failed';
  message?: string; tool?: string; finished?: number; references: AgentReference[];
};

async function result<T>(promise: Promise<AgentResult<T>>) {
  const value = await promise;
  if (!value.ok) throw new Error(value.error.message);
  return value.data;
}

function reduceRun(run: Run, event: AgentRunEvent): Run {
  const next = { ...run, seq: event.seq };
  switch (event.type) {
    case 'started': return next;
    case 'delta': return { ...next, answer: next.answer + event.text };
    case 'tool': return { ...next, tool: { reading: '正在读取选中的聊天内容…', ready: '已读取授权的聊天内容', denied: '聊天内容未能读取' }[event.state] };
    case 'completed': return { ...next, status: 'completed', answer: event.answer ?? next.answer, references: event.references, finished: Date.now() };
    case 'cancelled': return { ...next, status: 'cancelled', message: '已停止。' };
    case 'failed': return { ...next, status: 'failed', message: event.message };
  }
}

function Paragraph({ message }: { message: AgentMessage }) {
  const end = message.role === 'user';
  return <Message align={end ? 'end' : 'start'}>
    <MessageContent>
      <Bubble align={end ? 'end' : 'start'} variant={end ? 'secondary' : 'outline'}>
        <BubbleContent className="max-w-full wrap-anywhere whitespace-pre-wrap">{message.text}</BubbleContent>
      </Bubble>
    </MessageContent>
  </Message>;
}

export function AgentWorkspace({ userId, active }: { userId: string; active: boolean }) {
  const api = desktop().agent;
  const cache = useQueryClient();
  const navigate = useNavigate();
  const [selected, setSelected] = useState<string | null>(null);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [runs, setRuns] = useState<Record<string, Run>>({});
  const [sources, setSources] = useState<Record<string, AgentSourceSelection>>({});
  const [setup, setSetup] = useState(false);
  const [sourceDialog, setSourceDialog] = useState(false);
  const [mobileThreads, setMobileThreads] = useState(false);
  const [remove, setRemove] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [key, setKey] = useState('');
  const [model, setModel] = useState('');
  const scroll = useRef<HTMLDivElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const sourceButton = useRef<HTMLButtonElement>(null);
  const sessionListButton = useRef<HTMLButtonElement>(null);
  const follow = useRef(true);
  const statusKey = ['agent-status', userId];
  const listKey = ['agent-threads', userId];
  const status = useQuery({ queryKey: statusKey, queryFn: () => result(api.status()), enabled: active, retry: false });
  const usable = Boolean(status.data?.runtimeReady && status.data.model);
  const threads = useInfiniteQuery({ queryKey: listKey, enabled: active && usable, retry: false,
    initialPageParam: null as string | null, queryFn: ({ pageParam }) => result(api.list({ cursor: pageParam })),
    getNextPageParam: page => page.nextCursor });
  const allThreads = threads.data?.pages.flatMap(page => page.threads) ?? [];
  const current = selected ? allThreads.find(item => item.id === selected) : allThreads[0];
  const threadId = selected ?? current?.id ?? null;
  const currentRun = threadId ? runs[threadId] : undefined;
  const source = threadId ? sources[threadId] : undefined;
  const history = useInfiniteQuery({ queryKey: ['agent-history', userId, threadId], enabled: active && usable && Boolean(threadId),
    initialPageParam: null as string | null, queryFn: ({ pageParam }) => result(api.history({ threadId: threadId!, cursor: pageParam })),
    getNextPageParam: page => page.nextCursor, retry: false });
  const messages = history.data?.pages.slice().reverse().flatMap(page => page.messages) ?? [];
  const shown = currentRun && (currentRun.source || currentRun.status !== 'completed' || history.dataUpdatedAt < (currentRun.finished ?? 0))
    ? currentRun : undefined;

  useEffect(() => api.onRun(event => {
    setRuns(current => {
      const run = current[event.threadId];
      if (!run || run.id !== event.runId || run.seq >= event.seq) return current;
      return { ...current, [event.threadId]: reduceRun(run, event) };
    });
    if (event.type === 'completed' || event.type === 'failed' || event.type === 'cancelled') {
      void cache.invalidateQueries({ queryKey: ['agent-history', userId, event.threadId] });
      void cache.invalidateQueries({ queryKey: ['agent-threads', userId] });
    }
  }), [api, cache, userId]);

  useEffect(() => {
    const panel = scroll.current;
    if (active && panel && follow.current) panel.scrollTop = panel.scrollHeight;
  }, [active, threadId, messages.length, shown?.answer]);

  function select(id: string) { follow.current = true; setSelected(id); setMobileThreads(false); setNotice(''); }
  async function create() {
    setNotice(''); setBusy(true);
    try { const created = await result(api.create()); await threads.refetch(); select(created.id); }
    catch (error) { setNotice((error as Error).message); }
    finally { setBusy(false); }
  }

  async function configure(event: FormEvent) {
    event.preventDefault(); setBusy(true); setNotice('');
    try {
      const saved = await result(api.configure({ key, model: model.trim() }));
      cache.setQueryData(statusKey, saved);
      setKey(''); setSetup(false);
    } catch (error) { setNotice((error as Error).message); }
    finally { setBusy(false); }
  }

  async function send(event?: FormEvent) {
    event?.preventDefault();
    if (!threadId || !usable || currentRun?.status === 'running') return;
    const text = drafts[threadId]?.trim();
    if (!text) return;
    follow.current = true;
    const runId = createClientMsgId();
    setNotice('');
    setRuns(current => {
      const next = { ...current };
      if (!next[threadId] && Object.keys(next).length >= 24) {
        const oldest = Object.keys(next).find(id => next[id].status !== 'running');
        if (oldest) delete next[oldest];
      }
      next[threadId] = { id: runId, seq: 0, text, answer: '', source: Boolean(source), status: 'running', references: [] };
      return next;
    });
    setDrafts(current => ({ ...current, [threadId]: '' }));
    setSources(current => {
      const next = { ...current }; delete next[threadId]; return next;
    });
    try { await result(api.submit({ threadId, runId, text, ...(source ? { source } : {}) })); }
    catch (error) {
      setRuns(current => current[threadId]?.id === runId && current[threadId].status === 'running'
        ? { ...current, [threadId]: { ...current[threadId], status: 'failed', message: (error as Error).message } } : current);
    }
  }

  async function reference(runId: string, item: AgentReference) {
    try {
      const target = await result(api.openReference({ runId, referenceId: item.id }));
      await chatSession.jumpToMessage(target.roomId, target.messageId, target.sequence);
      navigate('/');
    } catch (error) { setNotice((error as Error).message); }
  }

  const threadList = <ThreadList items={allThreads} selected={threadId} onSelect={select} more={threads.hasNextPage}
    loading={threads.isFetching} onMore={() => void threads.fetchNextPage()} />;
  const draft = threadId ? drafts[threadId] ?? '' : '';

  return <div className="flex h-full min-h-0 min-w-0">
    <aside className="hidden w-56 shrink-0 flex-col border-r md:flex" aria-label="Agent 会话">
      <div className="flex items-center justify-between px-3 py-2">
        <h2 className="font-medium">Agent</h2>
        <Button type="button" variant="ghost" size="icon" disabled={!usable || busy} aria-label="新建 Agent 对话" onClick={() => void create()}>
          <Plus aria-hidden="true" />
        </Button>
      </div>
      {threadList}
    </aside>
    <section className="flex min-h-0 min-w-0 flex-1 flex-col" aria-label="Agent 对话">
      <header className="flex min-h-16 shrink-0 items-center justify-between gap-2 border-b px-2 sm:px-4">
        <div className="flex min-w-0 items-center gap-2">
          <Button ref={sessionListButton} type="button" variant="ghost" size="icon" aria-label="打开 Agent 会话" className="md:hidden" onClick={() => setMobileThreads(true)}><List aria-hidden="true" /></Button>
          <h1 className="min-w-0 truncate font-semibold">{current?.title || 'Agent 对话'}</h1>
        </div>
        <div className="flex items-center gap-2">
          {status.data?.model && <span className="hidden max-w-32 truncate text-xs text-muted-foreground lg:block">{status.data.model}</span>}
          {threadId && <Button type="button" variant="ghost" disabled={currentRun?.status === 'running'} onClick={() => setRemove(threadId)}>删除</Button>}
          <Button ref={settingsButton} type="button" variant="ghost" size="icon" aria-label="模型设置" onClick={() => { setModel(status.data?.model ?? ''); setKey(''); setNotice(''); setSetup(true); }}>
            <Settings2 aria-hidden="true" />
          </Button>
        </div>
      </header>
      <div ref={scroll} role="log" aria-label="Agent 消息" aria-live={currentRun?.status === 'running' ? 'off' : 'polite'} tabIndex={0}
        className="min-h-0 flex-1 overflow-y-auto px-3 py-4 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring sm:px-5"
        onScroll={event => { const el = event.currentTarget; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80; }}>
        <div className="mx-auto flex max-w-3xl flex-col gap-4">
          {notice && !setup && <Alert variant="destructive"><AlertDescription>{notice}</AlertDescription></Alert>}
          {status.isPending && <p role="status" className="text-sm text-muted-foreground">正在检查 Agent…</p>}
          {status.isError && <p role="alert" className="text-sm">{status.error.message}</p>}
          {status.data && !status.data.runtimeReady && <p className="text-sm text-muted-foreground">未安装同频支持的 Agent 运行时。</p>}
          {status.data?.runtimeReady && !status.data.model && <p className="text-sm text-muted-foreground">配置模型和你的 OpenAI API Key 后开始对话。</p>}
          {threads.isError && <p role="alert" className="text-sm">{threads.error.message}</p>}
          {history.isError && <p role="alert" className="text-sm">{history.error.message}</p>}
          {usable && !threadId && <Button type="button" className="self-start" disabled={busy} onClick={() => void create()}>新建对话</Button>}
          {history.hasNextPage && <Button type="button" variant="ghost" className="self-center" disabled={history.isFetching} onClick={() => { follow.current = false; void history.fetchNextPage(); }}>加载更早的消息</Button>}
          {messages.map(message => <Paragraph key={message.id} message={message} />)}
          {shown && <>
            <Paragraph message={{ id: shown.id, role: 'user', text: shown.text }} />
            {shown.tool && <p role="status" className="text-sm text-muted-foreground">{shown.tool}</p>}
            {shown.answer && <Paragraph message={{ id: `${shown.id}-answer`, role: 'assistant', text: shown.answer }} />}
            {shown.references.length > 0 && <div className="flex flex-wrap gap-2" aria-label="回复来源">
              {shown.references.map((item, index) => <Button key={item.id} type="button" variant="outline" size="sm" onClick={() => void reference(shown.id, item)}>来源 {index + 1}</Button>)}
            </div>}
            {shown.message && <p role={shown.status === 'failed' ? 'alert' : 'status'} className="text-sm text-muted-foreground">{shown.message}</p>}
          </>}
        </div>
      </div>
      {threadId && usable && <form onSubmit={event => void send(event)} className="shrink-0 border-t p-2 sm:p-4">
        <div className="mx-auto flex max-w-3xl flex-col gap-2">
          {source && <Button type="button" variant="outline" size="sm" className="self-start" aria-label="移除已选择的聊天来源"
            onClick={() => setSources(current => { const next = { ...current }; delete next[threadId]; return next; })}>已选 {source.sequences.length} 条聊天内容 ×</Button>}
          <Textarea aria-label="输入 Agent 消息" placeholder="输入消息" value={draft} rows={2}
            className="max-h-40 resize-none" onChange={event => setDrafts(current => ({ ...current, [threadId]: event.target.value }))}
            onKeyDown={event => {
              if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); void send(); }
            }} />
          <div className="flex items-center justify-between gap-2">
            <Button ref={sourceButton} type="button" variant="ghost" size="sm" onClick={() => setSourceDialog(true)}>添加聊天内容</Button>
            {currentRun?.status === 'running' ? (
              <Button type="button" variant="outline" size="sm" onClick={() => void result(api.stop({ threadId, runId: currentRun.id })).catch(error => setNotice(error.message))}>
                <Square aria-hidden="true" />停止
              </Button>
            ) : <Button type="submit" size="sm" disabled={!draft.trim()}>发送</Button>}
          </div>
        </div>
      </form>}
    </section>
    <Dialog open={active && setup} onOpenChange={open => { if (!busy) { setSetup(open); if (!open) setKey(''); } }}>
      <DialogContent closeLabel="关闭模型设置" onCloseAutoFocus={event => { event.preventDefault(); settingsButton.current?.focus(); }}>
        <DialogHeader><DialogTitle>模型设置</DialogTitle><DialogDescription>使用你的 OpenAI API Key。密钥由本机系统加密存储。</DialogDescription></DialogHeader>
        <form onSubmit={event => void configure(event)} className="flex flex-col gap-3">
          {notice && <Alert variant="destructive"><AlertDescription>{notice}</AlertDescription></Alert>}
          <Label htmlFor="agent-model">模型</Label>
          <Input id="agent-model" autoComplete="off" value={model} onChange={event => setModel(event.target.value)} required />
          <Label htmlFor="agent-key">API Key</Label>
          <Input id="agent-key" type="password" maxLength={512} autoComplete="new-password" value={key} onChange={event => setKey(event.target.value)} required />
          <DialogFooter><Button type="submit" disabled={busy}>{busy ? '正在保存…' : '保存模型设置'}</Button></DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
    {active && sourceDialog && threadId && <AgentSourceDialog userId={userId} onClose={() => setSourceDialog(false)}
      restoreFocus={() => sourceButton.current?.focus()} onAttach={selection => {
        setSources(current => ({ ...current, [threadId]: selection })); setSourceDialog(false);
      }} />}
    <Sheet open={active && mobileThreads} onOpenChange={setMobileThreads}>
      <SheetContent side="left" closeLabel="关闭 Agent 会话" className="overflow-hidden"
        onCloseAutoFocus={event => { event.preventDefault(); sessionListButton.current?.focus(); }}>
        <SheetHeader><SheetTitle>Agent 会话</SheetTitle><SheetDescription className="sr-only">选择或新建 Agent 对话。</SheetDescription></SheetHeader>
        <Button type="button" className="mx-4" disabled={!usable || busy} onClick={() => void create()}>新建对话</Button>
        {threadList}
      </SheetContent>
    </Sheet>
    <ConfirmDialog open={active && Boolean(remove)} onOpenChange={open => { if (!open) setRemove(null); }} title="删除 Agent 对话"
      description="删除后将无法继续这个对话。" confirmLabel="删除" destructive pending={busy} error="" onConfirm={() => {
        if (!remove) return;
        setBusy(true);
        void result(api.remove({ threadId: remove })).then(async () => { setSelected(null); setRemove(null); await threads.refetch(); })
          .catch(error => { setRemove(null); setNotice(error.message); }).finally(() => setBusy(false));
      }} />
  </div>;
}

function ThreadList({ items, selected, onSelect, more, loading, onMore }: {
  items: AgentThread[]; selected: string | null; onSelect: (id: string) => void; more: boolean; loading: boolean; onMore: () => void;
}) {
  return <div className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto px-2 py-2">
    {items.map(item => <Button type="button" key={item.id} variant={item.id === selected ? 'secondary' : 'ghost'}
      aria-current={item.id === selected ? 'true' : undefined} className="justify-start" onClick={() => onSelect(item.id)}>
      <span className="truncate">{item.title || '新对话'}</span>
    </Button>)}
    {more && <Button type="button" variant="ghost" disabled={loading} onClick={onMore}>更多对话</Button>}
  </div>;
}
