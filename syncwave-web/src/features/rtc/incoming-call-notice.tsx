import { skipToken, useQuery } from '@tanstack/react-query';
import { PhoneIncoming, Video } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createClientMsgId } from '../../shared/lib/random-id';
import type { CallView } from '../../shared/realtime/protocol';
import { Button } from '../../shared/ui/button';
import { UserAvatar } from '@/shared/components/user-avatar';
import { RoomTitle } from '../chat/chat-parts';
import { chatKeys } from '../chat/query-keys';
import { useProfile, useRooms } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import { emptyCalls, incomingCalls, type CallState } from './call-state';
import { focusRtcWorkspaceNavigation, useRtcAvailable } from './call-controls';
import { useRtcMedia } from './media-session';

function Invitation({ view, userId }: { view: CallView; userId: string }) {
  const profile = useProfile(view.initiator_user_id).data;
  const room = useRooms().data?.[view.room_id];
  const group = room?.type === 'group';
  const name = profile?.display_name || profile?.username;
  const video = view.media_kind === 'video';
  const title = video ? '视频来电' : '语音来电';
  const Icon = video ? Video : PhoneIncoming;
  const [commandId] = useState(createClientMsgId);
  const [acceptId] = useState(createClientMsgId);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const rtcAvailable = useRtcAvailable();
  const inCall = useRtcMedia(state => state.current !== null);
  const alert = useRef<HTMLDivElement>(null);
  const restoreOnRemoval = useRef(false);

  useLayoutEffect(() => {
    const element = alert.current;
    return () => {
      const active = document.activeElement;
      if (!element?.contains(active) && !(restoreOnRemoval.current && (!active || active === document.body))) return;
      focusRtcWorkspaceNavigation();
    };
  }, []);

  async function respond(accept: boolean) {
    if (pending) return;
    restoreOnRemoval.current = Boolean(alert.current?.contains(document.activeElement));
    setPending(true);
    setError('');
    try {
      if (accept) await chatSession.acceptRtcCall(view.call_id, acceptId);
      else await chatSession.declineCall(view.call_id, commandId);
    } catch {
      setError(accept ? '接听失败，请重试。' : '拒绝失败，请重试。');
    } finally {
      setPending(false);
    }
  }

  return <div ref={alert} className="flex min-w-0 flex-wrap items-center gap-2 border-b border-border bg-card px-3 py-2 sm:gap-3 sm:px-5">
    <div aria-hidden="true"><UserAvatar profile={profile} className="size-10 rounded-lg" /></div>
    <div role="status" aria-label={title} className="min-w-0 flex-1 basis-24">
      <div className="flex min-w-0 gap-2 text-sm font-semibold">
        {group ? <RoomTitle room={room} currentUserId={userId} /> : <span className="truncate">{name || title}</span>}
      </div>
      {(name || group) && <div className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
        <Icon className="size-3.5 shrink-0" aria-hidden="true" />
        <span className="shrink-0">{title}</span>
        {group && name && <span className="truncate">· {name}</span>}
      </div>}
    </div>
    <div role="group" aria-label="来电操作" className="flex flex-wrap items-center gap-2" aria-busy={pending}>
      <Button type="button" variant="outline" onClick={() => void respond(false)} aria-disabled={pending}>拒绝</Button>
      {rtcAvailable && !inCall && <Button type="button" onClick={() => void respond(true)} aria-disabled={pending}>接听</Button>}
    </div>
    {error && <p role="alert" className="basis-full text-sm text-destructive">{error}</p>}
  </div>;
}

export function IncomingCallNotice({ userId }: { userId: string }) {
  const { data } = useQuery<CallState>({ queryKey: chatKeys.activeCalls, queryFn: skipToken });
  const [clock, setClock] = useState(Date.now);
  const candidates = incomingCalls(data ?? emptyCalls(), userId, clock);
  const first = candidates[0];
  const expiresAt = first?.expiresAt;
  useEffect(() => {
    if (expiresAt === undefined) return;
    const timer = setTimeout(() => setClock(Date.now()), Math.max(0, expiresAt - Date.now()));
    return () => clearTimeout(timer);
  }, [expiresAt]);

  if (!first) return null;
  return <div className="shrink-0"><Invitation key={first.view.call_id} view={first.view} userId={userId} /></div>;
}
