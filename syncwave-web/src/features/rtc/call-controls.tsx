import { useQuery } from '@tanstack/react-query';
import { Track } from 'livekit-client';
import { Maximize2, Mic, MicOff, Minimize2, MonitorUp, Phone, PhoneOff, Video, VideoOff, Volume2 } from 'lucide-react';
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { desktop, type RtcDisplaySource } from '../../shared/api/desktop';
import { createClientMsgId } from '../../shared/lib/random-id';
import { cn } from '../../shared/lib/utils';
import type { CallView } from '../../shared/realtime/protocol';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, DialogTrigger } from '../../shared/ui/dialog';
import type { RoomSummary } from '../../shared/api/chat-types';
import { UserAvatar } from '@/shared/components/user-avatar';
import { RoomTitle, useDirectPeer } from '../chat/chat-parts';
import { chatKeys } from '../chat/query-keys';
import { useRooms } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import type { CallState } from './call-state';
import { CallDeviceDialog } from './call-device-dialog';
import { CallMemberPicker, GroupCallMembers } from './group-call-members';
import { useRtcMedia } from './media-session';

export function useRtcAvailable() {
  return useQuery({ queryKey: ['rtc', 'available'], queryFn: () => desktop().rtc.available(), staleTime: Infinity, retry: false }).data === true;
}

export function StartRtcCall({ roomId, kind, groupUserId }: { roomId: string; kind: CallView['media_kind']; groupUserId?: string }) {
  const enabled = useRtcAvailable();
  const current = useRtcMedia(state => state.current);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const command = useRef<string | null>(null);
  if (!enabled) return null;

  async function start() {
    if (pending) return;
    command.current ??= createClientMsgId();
    setPending(true);
    setError(false);
    try {
      await chatSession.startRtcCall(roomId, kind, command.current);
      command.current = null;
    } catch {
      setError(true);
    } finally {
      setPending(false);
    }
  }

  const label = kind === 'video' ? '发起视频通话' : '发起语音通话';
  const Icon = kind === 'video' ? Video : Phone;
  if (groupUserId) return <Dialog open={selecting} onOpenChange={setSelecting}>
    <DialogTrigger asChild>
      <Button type="button" variant="ghost" size="icon" className="size-11" aria-label={label} title={label}
        disabled={Boolean(current)}><Icon aria-hidden="true" /></Button>
    </DialogTrigger>
    <DialogContent>
      <DialogHeader>
        <DialogTitle>{label}</DialogTitle>
        <DialogDescription className="sr-only">选择要加入通话的群成员</DialogDescription>
      </DialogHeader>
      {selecting && <CallMemberPicker roomId={roomId} excluded={new Set([groupUserId])}
        limit={15} submitLabel="开始通话" onSubmit={async (commandId, memberIds) => {
          await chatSession.startRtcCall(roomId, kind, commandId, memberIds);
          setSelecting(false);
        }} />}
    </DialogContent>
  </Dialog>;

  return <div className="flex shrink-0 items-center gap-2">
    {error && <span role="status" className="text-xs text-destructive">发起失败</span>}
    <Button type="button" variant="ghost" size="icon" className="size-11" aria-label={label} title={label}
      disabled={pending || Boolean(current)} onClick={() => void start()}><Icon aria-hidden="true" /></Button>
  </div>;
}

const statuses = {
  waiting: '等待接听', connecting: '正在连接', connected: '通话中', reconnecting: '正在重连', failed: '媒体连接已中断',
  stopped: '本机媒体已关闭',
};

export function focusRtcWorkspaceNavigation() {
  const navigation = document.querySelector('nav[aria-label="主导航"]');
  const target = navigation?.querySelector<HTMLElement>('button[aria-current="page"]') ?? navigation?.querySelector('button');
  target?.focus();
}

function CallDuration({ connectedAt }: { connectedAt: string }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const clock = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(clock);
  }, []);

  const started = Date.parse(connectedAt);
  if (!Number.isFinite(started)) return null;
  const seconds = Math.max(0, Math.floor((now - started) / 1000));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor(seconds / 60) % 60;
  const time = [minutes, seconds % 60].map(part => String(part).padStart(2, '0')).join(':');
  return <time aria-label="通话时长" className="shrink-0 tabular-nums">{hours ? `${hours}:${time}` : time}</time>;
}

function RemoteVideo({ track }: { track: Track }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    track.attach(element);
    return () => { track.detach(element); };
  }, [track]);
  const shared = track.source === Track.Source.ScreenShare;
  const name = shared ? '屏幕共享' : '远端摄像头';
  return <figure className={cn('min-w-0 overflow-hidden rounded-xl border border-border bg-background', shared && 'col-span-full')}>
    <video data-rtc-remote-video="" data-rtc-source={track.source} data-rtc-track-sid={track.sid} aria-label={name}
      ref={ref} autoPlay playsInline muted className="aspect-video max-h-[48dvh] w-full bg-muted object-contain" />
    <figcaption className="px-3 py-2 text-xs text-muted-foreground">{name}</figcaption>
  </figure>;
}

function DirectCallAvatar({ room, userId }: { room: RoomSummary; userId: string }) {
  const peer = useDirectPeer(room, userId);
  return <UserAvatar profile={peer.profile.data}
    className="size-16 border border-border bg-card sm:size-24 [&_[data-slot=avatar-fallback]]:bg-card [&_[data-slot=avatar-fallback]]:text-2xl" />;
}

function Controls({ userId, compact, onToggle }: { userId: string; compact: boolean; onToggle: () => void }) {
  const current = useRtcMedia(state => state.current);
  const call = useQuery<CallState>({ queryKey: chatKeys.activeCalls, enabled: false }).data?.entries[current?.callId ?? '']?.view;
  const rooms = useRooms().data;
  const room = call && rooms?.[call.room_id];
  const [commandId] = useState(createClientMsgId);
  const region = useRef<HTMLElement>(null);
  const toggleButton = useRef<HTMLButtonElement>(null);
  const shareButton = useRef<HTMLButtonElement>(null);
  type Operation = 'mic' | 'camera' | 'share' | 'audio' | 'leave';
  const [pending, setPending] = useState<Partial<Record<Operation, boolean>>>({});
  const [error, setError] = useState('');
  const [sources, setSources] = useState<RtcDisplaySource[] | null>(null);

  useLayoutEffect(() => {
    const element = region.current;
    toggleButton.current?.focus();
    return () => {
      if (element?.contains(document.activeElement)) focusRtcWorkspaceNavigation();
    };
  }, []);

  if (!current) return null;
  const connected = current.phase === 'connected';
  const video = current.kind === 'video';
  const cancelling = current.phase === 'waiting' || (call?.state === 'ringing' && call.initiator_user_id === userId);
  const kind = video ? '视频通话' : '语音通话';
  const CallIcon = video ? Video : Phone;
  const micLabel = current.microphone ? '关闭麦克风' : '开启麦克风';
  const MicIcon = current.microphone ? Mic : MicOff;
  const camLabel = current.camera ? '关闭摄像头' : '开启摄像头';
  const CamIcon = current.camera ? Video : VideoOff;

  async function run(operation: Operation, action: () => Promise<void>, failure: string) {
    if (pending[operation] || pending.leave) return;
    setPending(current => ({ ...current, [operation]: true }));
    setError('');
    try { await action(); }
    catch { setError(failure); }
    finally { setPending(current => ({ ...current, [operation]: false })); }
  }

  const leave = <Button type="button" variant="destructive" className={compact ? undefined : 'ml-auto'} aria-disabled={pending.leave} aria-busy={pending.leave}
    onClick={() => void run('leave', () => chatSession.leaveRtcCall(commandId), '结束通话失败，请重试。')}>
    <PhoneOff aria-hidden="true" />{cancelling ? '取消通话' : '离开通话'}
  </Button>;

  return <section ref={region} aria-label="通话控制" data-rtc-layout={compact ? 'compact' : 'expanded'}
    className={cn('flex min-w-0 flex-col bg-card text-card-foreground', compact ? 'shrink-0 border-b' : 'min-h-0 flex-1')}>
    <header className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b bg-card px-3 py-2 sm:px-5">
      <div aria-hidden="true" className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-secondary text-secondary-foreground">
        <CallIcon className="size-5" />
      </div>
      <div className="min-w-0 flex-1 basis-24">
        <h2 className="flex min-w-0 text-sm font-semibold leading-5">{room ? <RoomTitle room={room} currentUserId={userId} /> : kind}</h2>
        <div className="flex flex-wrap items-center gap-x-2 text-xs leading-5 text-muted-foreground">
          {room && <span>{kind}</span>}
          <span role="status">{pending.leave ? '正在结束通话' : statuses[current.phase]}</span>
          {call?.connected_at && <CallDuration connectedAt={call.connected_at} />}
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button ref={toggleButton} type="button" variant="outline" aria-expanded={!compact} aria-controls="rtc-expanded-controls" onClick={onToggle}>
          {compact ? <Maximize2 aria-hidden="true" /> : <Minimize2 aria-hidden="true" />}
          {compact ? '展开通话' : '收起通话'}
        </Button>
        {compact && leave}
      </div>
    </header>
    <div id="rtc-expanded-controls" className={cn('min-h-0 flex-1 flex-col', compact ? 'hidden' : 'flex')}>
      <div role="region" aria-label="通话画面" tabIndex={current.videos.length > 1 ? 0 : undefined}
        className="min-h-0 flex-1 overflow-auto bg-muted/50 p-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring sm:p-5">
        {current.videos.length > 0 ? <div aria-label="远端视频"
          className={cn('mx-auto grid min-h-full items-start gap-3', current.videos.length === 1
            ? 'max-w-[calc(48dvh*16/9)] content-center' : 'max-w-6xl grid-cols-[repeat(auto-fit,minmax(min(100%,16rem),1fr))] content-start')}>
          {[...current.videos].sort((a, b) => Number(b.source === Track.Source.ScreenShare) - Number(a.source === Track.Source.ScreenShare))
            .map(track => <RemoteVideo key={track.sid ?? track.mediaStreamTrack.id} track={track} />)}
        </div> : <div className="flex h-full min-h-24 flex-col items-center justify-center gap-3 text-center">
          {room?.type === 'direct' ? <DirectCallAvatar room={room} userId={userId} /> : (
            <div className="flex size-16 items-center justify-center rounded-full border border-border bg-card text-primary sm:size-24" aria-hidden="true">
              <CallIcon className="size-7 sm:size-9" />
            </div>
          )}
          {connected && video && <p className="text-sm text-muted-foreground">暂无远端画面</p>}
        </div>}
      </div>
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t bg-card px-3 py-3 sm:px-5">
        <div className="flex min-w-0 flex-wrap gap-2">
          {connected && (
            <Button type="button" variant={current.microphone ? 'secondary' : 'outline'} disabled={pending.leave || pending.mic}
              onClick={() => void run('mic', () => chatSession.setCallMicrophone(!current.microphone), '麦克风操作失败。')}>
              <MicIcon aria-hidden="true" />{micLabel}
            </Button>
          )}
          {connected && video && (
            <Button type="button" variant={current.camera ? 'secondary' : 'outline'} disabled={pending.leave || pending.camera}
              onClick={() => void run('camera', () => chatSession.setCallCamera(!current.camera), '摄像头操作失败。')}>
              <CamIcon aria-hidden="true" />{camLabel}
            </Button>
          )}
          {connected && video && <Button ref={shareButton} type="button" variant={current.sharing ? 'secondary' : 'outline'} disabled={pending.leave || pending.share}
            onClick={() => void run('share', async () => {
              if (current.sharing) await chatSession.shareCallDisplay(null);
              else setSources(await chatSession.listCallDisplaySources());
            }, '无法共享屏幕。')}><MonitorUp aria-hidden="true" />{current.sharing ? '停止共享' : '共享屏幕'}</Button>}
          {current.playbackBlocked && <Button type="button" variant="outline" disabled={pending.leave || pending.audio}
            onClick={() => void run('audio', chatSession.playCallAudio, '无法播放通话音频。')}><Volume2 aria-hidden="true" />播放通话音频</Button>}
          {connected && <CallDeviceDialog video={video} />}
          {call?.my_seat.on_this_device && room?.type === 'group' && <GroupCallMembers callId={current.callId}
            callVersion={call.version} roomId={room.id} aclVersion={room.acl_version} userId={userId} />}
        </div>
        {!compact && leave}
      </div>
    </div>
    {error && sources === null && <p role="alert" className="px-3 pb-2 text-sm text-destructive sm:px-5">{error}</p>}
    <Dialog open={sources !== null} onOpenChange={open => { if (!open) setSources(null); }}>
      <DialogContent closeLabel="关闭共享选择" onCloseAutoFocus={event => {
        event.preventDefault();
        const source = shareButton.current;
        const toggle = toggleButton.current;
        if (source?.offsetParent && !source.disabled) source.focus();
        else if (toggle?.isConnected) toggle.focus();
        else focusRtcWorkspaceNavigation();
      }}>
        <DialogHeader>
          <DialogTitle>选择共享来源</DialogTitle>
          <DialogDescription className="sr-only">选择要共享的屏幕或窗口</DialogDescription>
        </DialogHeader>
        {sources?.length ? <div className="grid gap-2" aria-label="共享来源">
          {sources.map(source => <Button className="min-h-11 justify-start" type="button" variant="outline" key={source.id} disabled={pending.leave || pending.share}
            onClick={() => void run('share', async () => { await chatSession.shareCallDisplay(source.id); setSources(null); }, '无法共享所选来源。')}>
            <span className="truncate">{source.name}</span>
          </Button>)}
        </div> : <p role="status" className="text-sm text-muted-foreground">暂无可共享来源</p>}
        {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
      </DialogContent>
    </Dialog>
  </section>;
}

export function ActiveRtcCall({ userId, compact, onToggle, children }: {
  userId: string;
  compact: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  const id = useRtcMedia(state => state.current?.callId);
  return <div className="flex min-h-0 min-w-0 flex-1 flex-col">
    {id && <Controls key={id} userId={userId} compact={compact} onToggle={onToggle} />}
    <div className={cn('min-h-0 min-w-0 flex-1', id && !compact ? 'hidden' : 'flex')}>{children}</div>
  </div>;
}
