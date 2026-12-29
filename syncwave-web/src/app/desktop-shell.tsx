import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Aperture, ArrowUpRight, Bot, Check, CircleAlert, Database, Images, LoaderCircle, LogOut, MessageCircleMore, Minus, Radio, Server, Settings, ShieldCheck, Square, UsersRound, X } from 'lucide-react';
import { useLocation, useNavigate } from 'react-router-dom';
import { desktop, type AuthUser } from '../shared/api/desktop';
import { ChatWorkspace } from '../features/chat/chat-workspace';
import { ContactsWorkspace } from '../features/contacts/contacts-workspace';
import { MomentsWorkspace } from '../features/moments/moments-workspace';
import { AgentWorkspace } from '../features/agent/agent-workspace';
import { IncomingCallNotice } from '../features/rtc/incoming-call-notice';
import { ActiveRtcCall } from '../features/rtc/call-controls';
import { useRtcMedia } from '../features/rtc/media-session';
import { useChatStore } from '../features/chat/chat-store';
import { chatSession } from '../features/chat/session-runtime';
import { UserAvatar } from '@/shared/components/user-avatar';
import { Alert, AlertDescription, AlertTitle } from '../shared/ui/alert';
import { Badge } from '../shared/ui/badge';
import { Button } from '../shared/ui/button';
import { Card, CardAction, CardContent, CardFooter, CardHeader, CardTitle } from '../shared/ui/card';
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '../shared/ui/dialog';
import { Input } from '../shared/ui/input';
import { Label } from '../shared/ui/label';
import { Separator } from '../shared/ui/separator';

const services = [
  { id: 'identity' as const, name: 'Identity', title: '身份服务', icon: ShieldCheck },
  { id: 'collaboration' as const, name: 'Collaboration', title: '协作服务', icon: Database },
  { id: 'realtime' as const, name: 'Realtime', title: '实时服务', icon: Radio },
  { id: 'social' as const, name: 'Social', title: '社交服务', icon: Images },
];
const labels = { ok: '正常', degraded: '已降级', unavailable: '不可用' };
const reasons = {
  response: '', not_ready: '必需依赖未就绪（HTTP 503）。',
  http_error: '服务返回非预期 HTTP 状态。', invalid_response: '健康响应不符合约定。',
  timeout: '检查超过 2 秒时限。', network_error: '无法连接服务，请确认后端已启动。',
  cancelled: '检查已取消。', busy: '已有检查进行中，请稍后手动检查。',
};
const checkLabels = { postgres: 'PostgreSQL', redis: 'Redis', nats: 'NATS' };

function statusVariant(state: string) {
  if (state === 'ok') return 'default' as const;
  if (state === 'unavailable') return 'destructive' as const;
  if (state === 'degraded' || state === 'loading') return 'secondary' as const;
  return 'outline' as const;
}

function HealthCard({ service, endpoint, infoError }: {
  service: typeof services[number];
  endpoint?: string;
  infoError: boolean;
}) {
  const query = useQuery({
    queryKey: ['health', service.id], queryFn: () => desktop().checkHealth(service.id),
    enabled: false, retry: false, refetchOnMount: false,
    refetchOnWindowFocus: false, refetchOnReconnect: false,
  });
  const state = query.isFetching ? 'loading' : query.isError ? 'unavailable' : query.data?.status ?? 'idle';
  const Icon = service.icon;
  const message = query.isError ? query.error.message : query.data && reasons[query.data.reason];
  return <Card data-service={service.id} data-state={state} className="min-w-0 gap-3 rounded-xl py-4 shadow-none">
    <CardHeader className="px-4">
      <div className="flex items-center gap-2">
        <span className="flex size-8 items-center justify-center rounded-lg bg-muted text-foreground"><Icon className="size-4" aria-hidden="true" /></span>
        <CardTitle className="text-sm">{service.title}</CardTitle>
      </div>
      <CardAction>
        <Badge variant={statusVariant(state)}>{state === 'idle' ? '未检查' : state === 'loading' ? '检查中' : labels[state]}</Badge>
      </CardAction>
    </CardHeader>
    <CardContent className="flex flex-1 flex-col gap-2 px-4 text-sm">
      <Label className="sr-only" htmlFor={'endpoint-' + service.id}>{service.title}地址</Label>
      <Input
        id={'endpoint-' + service.id}
        readOnly
        placeholder={infoError ? '未获取端点' : '读取中…'}
        value={endpoint ?? ''}
        className="h-11 bg-muted/50 font-mono text-xs md:text-xs"
      />
      <div className="flex flex-col gap-2" role="status" aria-live="polite">
      {message && <p className={query.isError || state === 'unavailable' ? 'text-destructive' : 'text-muted-foreground'}>{message}</p>}
      {query.data && <div className="flex flex-col gap-1">
        {Object.entries(query.data.checks).map(([key, check]) => check && <p key={key} className="flex items-center gap-1.5 text-xs">
          {check.status === 'ok' ? <Check className="size-3.5" aria-hidden="true" /> : <CircleAlert className="size-3.5" aria-hidden="true" />}
          {checkLabels[key as keyof typeof checkLabels]}：{check.status === 'ok' ? '正常' : check.status === 'timeout' ? '超时' : '不可用'}{check.required ? '（必需）' : '（可降级）'}
        </p>)}
      </div>}
      </div>
    </CardContent>
    <CardFooter className="px-4">
      <Button variant="outline" className="h-11" disabled={query.isFetching} onClick={() => void query.refetch()} aria-label={`检查${service.title}`}>
        <Server aria-hidden="true" />{query.isFetching ? '检查中…' : '检查'}<ArrowUpRight aria-hidden="true" />
      </Button>
    </CardFooter>
  </Card>;
}

import { DictationSettings } from '../features/chat/dictation-settings';

function SettingsDialog({ open, user }: { open: boolean; user: AuthUser }) {
  const info = useQuery({ queryKey: ['app-info'], queryFn: () => desktop().getAppInfo(), enabled: open, retry: false });
  const queryClient = useQueryClient();
  const [logoutError, setLogoutError] = useState('');
  const logout = useMutation({
    mutationFn: () => desktop().auth.logout(),
    onSuccess: result => {
      if (!result.ok) { setLogoutError(result.error.message); return; }
      setLogoutError('');
      chatSession.stop();
      queryClient.setQueryData(['auth', 'me'], { ok: true, authenticated: false, expired: false });
      queryClient.removeQueries({ predicate: query => query.queryKey[0] !== 'auth' });
      void queryClient.invalidateQueries({ queryKey: ['auth', 'me'] });
    },
    onError: () => setLogoutError('无法退出登录，请重试。'),
  });
  return <DialogContent
    className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-[760px]"
    closeLabel="关闭设置"
  >
    <DialogHeader className="shrink-0 border-b px-5 py-5 pr-16 sm:px-6 sm:pr-16">
      <DialogTitle>设置</DialogTitle>
      <DialogDescription className="sr-only">同频桌面设置</DialogDescription>
    </DialogHeader>
    <div className="flex min-h-0 flex-col gap-6 overflow-y-auto px-5 py-5 sm:px-6">
      <section className="flex flex-col gap-3" aria-labelledby="settings-account-title">
        <h3 id="settings-account-title" className="font-semibold">账号</h3>
        <div className="flex flex-wrap items-center gap-3 rounded-xl border bg-muted/45 p-4">
          <UserAvatar profile={user} className="size-12 shrink-0" />
          <div className="min-w-24 flex-1">
            <p className="break-words font-semibold">{user.display_name || user.username}</p>
            <p className="break-words text-sm text-muted-foreground">@{user.username}</p>
          </div>
          <Button type="button" variant="outline" className="h-11 shrink-0" disabled={logout.isPending} onClick={() => logout.mutate()}>
            <LogOut aria-hidden="true" />{logout.isPending ? '退出中…' : '退出登录'}
          </Button>
        </div>
        {logoutError && <Alert variant="destructive" role="alert"><CircleAlert aria-hidden="true" /><AlertTitle>退出失败</AlertTitle><AlertDescription>{logoutError}</AlertDescription></Alert>}
      </section>
      {open && <DictationSettings />}
      <Separator />
      <section className="flex flex-col gap-3" aria-labelledby="settings-services-title">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 id="settings-services-title" className="font-semibold">服务诊断</h3>
          {info.data && <span className="text-sm text-muted-foreground">版本 {info.data.version}</span>}
        </div>
        {info.isError && <Alert variant="destructive"><CircleAlert aria-hidden="true" /><AlertTitle>桌面信息不可用</AlertTitle><AlertDescription>{info.error.message}</AlertDescription></Alert>}
        <div className="grid gap-3 sm:grid-cols-2">
          {services.map(service => (
            <HealthCard key={service.id} service={service} endpoint={info.data?.endpoints[service.id]} infoError={info.isError} />
          ))}
        </div>
      </section>
    </div>
    <DialogFooter className="shrink-0 border-t px-5 py-3 sm:px-6">
      <DialogClose asChild><Button>知道了</Button></DialogClose>
    </DialogFooter>
  </DialogContent>;
}

const workspaceButtonClass = 'size-11 rounded-xl border border-transparent hover:border-border hover:bg-transparent aria-[current=page]:border-foreground/20 aria-[current=page]:text-primary [&_svg]:size-5 min-[92.5rem]:h-14 min-[92.5rem]:w-full min-[92.5rem]:rounded-[14px] min-[92.5rem]:[&_svg]:size-7';

export function DesktopShell({ user }: { user: AuthUser }) {
  const [settings, setSettings] = useState(false);
  const [windowError, setWindowError] = useState('');
  const [agentVisited, setAgentVisited] = useState(false);
  const [compactCallId, setCompactCallId] = useState<string | null>(null);
  const callId = useRtcMedia(state => state.current?.callId ?? null);
  const compactCall = callId !== null && compactCallId === callId;
  const location = useLocation();
  const navigate = useNavigate();
  const ready = useChatStore(state => state.ready);
  const workspace = useChatStore(state => state.workspace);
  const activeWorkspace = location.pathname.startsWith('/moments')
    ? 'moments'
    : workspace === 'moments'
      ? 'messages'
      : workspace;
  const control = async (action: 'minimize' | 'toggleMaximize' | 'close') => {
    try { await desktop()[action](); } catch { setWindowError('窗口操作失败，请通过桌面应用运行。'); }
  };
  return <Dialog open={settings} onOpenChange={setSettings}>
    <div className="desktop-workspace flex h-dvh flex-col overflow-hidden rounded-[14px] border border-border bg-background text-foreground">
      <header className="flex h-11 shrink-0 items-center border-b bg-muted select-none min-[92.5rem]:h-[51px]" aria-label="窗口控制">
        <div className="title-drag h-full flex-1 [-webkit-app-region:drag]" />
        <div className="flex items-center pr-2 [-webkit-app-region:no-drag] [&>button]:size-11 min-[92.5rem]:pr-3 min-[92.5rem]:[&>button]:h-[50px] min-[92.5rem]:[&>button]:w-16 [&_svg]:size-5 min-[92.5rem]:[&_svg]:translate-y-2">
          <Button variant="ghost" size="icon" className="rounded-none" aria-label="最小化" onClick={() => void control('minimize')}><Minus aria-hidden="true" /></Button>
          <Button variant="ghost" size="icon" className="rounded-none" aria-label="最大化或还原" onClick={() => void control('toggleMaximize')}><Square aria-hidden="true" /></Button>
          <Button variant="ghost" size="icon" className="rounded-none" aria-label="关闭窗口" onClick={() => void control('close')}><X aria-hidden="true" /></Button>
        </div>
      </header>
      <IncomingCallNotice userId={user.id} />
      <div className="flex min-h-0 flex-1">
        <nav className="flex w-(--desktop-rail-width) shrink-0 flex-col items-center border-r bg-muted/85 px-2 py-4 min-[92.5rem]:pt-6 min-[92.5rem]:pb-5" aria-label="主导航">
          <div
            className="flex justify-center"
            role="img"
            aria-label="当前用户头像"
            title={user.display_name || user.username}
          >
            <UserAvatar profile={user} className="size-11 rounded-xl min-[92.5rem]:size-14 [&_[data-slot=avatar-fallback]]:rounded-none [&_[data-slot=avatar-fallback]]:bg-secondary [&_[data-slot=avatar-fallback]]:font-semibold [&_[data-slot=avatar-fallback]]:text-secondary-foreground" />
          </div>
          <div className="mt-5 flex w-full max-w-[82px] flex-col items-center gap-1 min-[92.5rem]:mt-7">
            <Button
              variant="ghost"
              size="icon"
              className={workspaceButtonClass}
              aria-current={activeWorkspace === 'messages' ? 'page' : undefined}
              aria-label="消息"
              title="消息"
              onClick={() => { setCompactCallId(callId); useChatStore.getState().setWorkspace('messages'); navigate('/'); }}
            >
              <MessageCircleMore aria-hidden="true" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              className={workspaceButtonClass}
              aria-current={activeWorkspace === 'contacts' ? 'page' : undefined}
              aria-label="通讯录"
              title="通讯录"
              onClick={() => { setCompactCallId(callId); useChatStore.getState().setWorkspace('contacts'); navigate('/'); }}
            >
              <UsersRound aria-hidden="true" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              className={workspaceButtonClass}
              aria-current={activeWorkspace === 'moments' ? 'page' : undefined}
              aria-label="朋友圈"
              title="朋友圈"
              onClick={() => { setCompactCallId(callId); useChatStore.getState().setWorkspace('moments'); navigate('/moments'); }}
            >
              <Aperture aria-hidden="true" />
            </Button>
            <Button variant="ghost" size="icon" className={workspaceButtonClass}
              aria-current={activeWorkspace === 'agent' ? 'page' : undefined} aria-label="Agent" title="Agent"
              onClick={() => { setCompactCallId(callId); setAgentVisited(true); useChatStore.getState().setWorkspace('agent'); navigate('/'); }}>
              <Bot aria-hidden="true" />
            </Button>
          </div>
          <DialogTrigger asChild>
            <Button variant="ghost" size="icon" className="mt-auto size-11 rounded-xl [&_svg]:size-5 min-[92.5rem]:[&_svg]:size-6" aria-label="设置" title="设置">
              <Settings aria-hidden="true" />
            </Button>
          </DialogTrigger>
        </nav>
        <ActiveRtcCall userId={user.id} compact={compactCall} onToggle={() => setCompactCallId(compactCall ? null : callId)}>
        {ready && agentVisited && <div className={activeWorkspace === 'agent' ? 'min-h-0 min-w-0 flex-1' : 'hidden'}>
          <AgentWorkspace userId={user.id} active={activeWorkspace === 'agent'} />
        </div>}
        {ready ? (
          activeWorkspace === 'contacts'
            ? <ContactsWorkspace user={user} />
            : activeWorkspace === 'moments'
              ? <MomentsWorkspace user={user} />
              : activeWorkspace === 'messages' ? <ChatWorkspace user={user} /> : null
        ) : (
          <div className="flex min-h-0 min-w-0 flex-1 items-center justify-center p-6" role="status">
            <LoaderCircle className="mr-2 size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            <span className="text-sm text-muted-foreground">正在准备会话…</span>
          </div>
        )}
        </ActiveRtcCall>
      </div>
      {windowError && <div className="p-2"><Alert variant="destructive"><CircleAlert aria-hidden="true" /><AlertTitle>窗口操作失败</AlertTitle><AlertDescription>{windowError}</AlertDescription></Alert></div>}
    </div>
    <SettingsDialog open={settings} user={user} />
  </Dialog>;
}
