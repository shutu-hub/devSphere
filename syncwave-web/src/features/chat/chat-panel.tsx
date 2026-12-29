import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ArrowLeft, Info } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import type { RoomSummary } from '../../shared/api/chat-types';
import { unblockContact } from '../../shared/api/chat';
import { MAX_MESSAGE_CONTENT_BYTES, utf8ByteLength } from '../../shared/lib/bytes';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Textarea } from '../../shared/ui/textarea';
import { AddFriendDialog } from '../contacts/add-friend-dialog';
import { refreshSegments, retryGuard, runRelationWrite } from '../contacts/relation-actions';
import { useChatStore } from './chat-store';
import { ConnectionStatus } from './connection-status';
import { errorText, isMuted } from './format';
import { normalizeRole } from './model/rooms';
import { isProtocolBlocked } from './model/connection';
import { useBlocks, useContacts, useFriendRequests, useMessages, useRoomInfo } from './queries';
import { chatSession } from './session-runtime';
import { GroupInfoSheet } from '../groups/group-info-sheet';
import { GroupInfoSidebar } from '../groups/group-info-sidebar';
import { DirectInfoSheet } from '../contacts/direct-info-sheet';
import { MessageList } from './message-list';
import { UserAvatar } from '@/shared/components/user-avatar';
import { RoomTitle, useDirectPeer } from './chat-parts';
import { RoomAvatar } from '../files/room-avatar';
import { AttachmentComposer } from '../files/attachment-composer';
import { StickerPicker } from '../stickers/sticker-picker';
import { StartRtcCall } from '../rtc/call-controls';
import { ComposerDictationButton, ComposerDictationPreview, useComposerDictation } from './composer-dictation';

type GateKind = 'ready' | 'loading' | 'error' | 'blocked' | 'not_friend' | 'incoming' | 'outgoing' |
  'guard_pending' | 'guard_failed' | 'muted' | 'mute_all' | 'inactive' | 'protocol';

type Gate = { disabled: boolean; reason: string; kind: GateKind };

const READY_GATE: Gate = { disabled: false, reason: '', kind: 'ready' };

export function ChatPanel({
  user,
  room,
  onBack,
}: {
  user: AuthUser;
  room: RoomSummary;
  onBack: () => void;
}) {
  const messages = useMessages(room.id);
  const groupInfo = useRoomInfo(room.id, room.type === 'group');
  const refetchGroupInfo = groupInfo.refetch;
  const wideViewport = useWideViewport();
  const lastAclVersionRef = useRef(room.acl_version);
  const visible = useDocumentVisible();
  const draftEntry = useChatStore(state => state.drafts[room.id]);
  const draft = draftEntry?.text ?? '';
  const storageError = useChatStore(state => state.storageError);
  const guards = useChatStore(state => state.guards);
  const connection = useChatStore(state => state.connection);
  const composingRef = useRef(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const selectionRef = useRef<{ start: number; end: number } | null>(null);
  const infoButtonRef = useRef<HTMLButtonElement>(null);
  const [localError, setLocalError] = useState('');
  const [infoOpen, setInfoOpen] = useState(false);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [sendPending, setSendPending] = useState(false);
  const [addFriendOpen, setAddFriendOpen] = useState(false);
  const [unblockPending, setUnblockPending] = useState(false);
  const [gateRefreshPending, setGateRefreshPending] = useState(false);

  const direct = room.type === 'direct';
  const directPeer = useDirectPeer(room, user.id);
  const contacts = useContacts(direct);
  const requests = useFriendRequests(direct);
  const blocks = useBlocks(direct);
  const peerId = direct ? directPeer.peerId : '';
  const memberCountText = direct
    ? ''
    : groupInfo.isPending
      ? '成员数加载中…'
      : groupInfo.isError
        ? '成员数不可用'
        : groupInfo.data
          ? `${groupInfo.data.memberCount} 位成员`
          : '';

  let gate: Gate = READY_GATE;
  if (direct) {
    const peerGuards = Object.values(guards).filter(guard => guard.targetId === peerId && guard.blocksSending);
    const failedGuard = peerGuards.find(guard => guard.state === 'failed');
    const pendingGuard = peerGuards.some(guard => guard.state === 'pending');
    if (!peerId) {
      gate = directPeer.membersError
        ? { disabled: true, reason: '无法确认联系人状态，请重试。', kind: 'error' }
        : { disabled: true, reason: '正在确认联系人状态…', kind: 'loading' };
    } else if (contacts.isPending || requests.isPending || blocks.isPending) {
      gate = { disabled: true, reason: '正在确认联系人状态…', kind: 'loading' };
    } else if (contacts.isError || requests.isError || blocks.isError) {
      gate = { disabled: true, reason: '无法确认联系人状态，请重试。', kind: 'error' };
    } else if (failedGuard) {
      gate = { disabled: true, reason: '联系人状态尚未确认，请刷新后重试。', kind: 'guard_failed' };
    } else if (pendingGuard) {
      gate = { disabled: true, reason: '正在更新联系人状态…', kind: 'guard_pending' };
    } else if (blocks.data?.some(item => item.user_id === peerId)) {
      gate = { disabled: true, reason: '你已将对方加入黑名单，无法发送消息。', kind: 'blocked' };
    } else if (!contacts.data?.some(item => item.user_id === peerId)) {
      const incoming = requests.data?.some(item =>
        item.status === 'pending' && item.requester_id === peerId && item.target_id === user.id);
      const outgoing = requests.data?.some(item =>
        item.status === 'pending' && item.requester_id === user.id && item.target_id === peerId);
      if (incoming) {
        gate = { disabled: true, reason: '对方已发送好友申请，请前往“新的朋友”处理。', kind: 'incoming' };
      } else if (outgoing) {
        gate = { disabled: true, reason: '好友申请已发送，等待对方接受。', kind: 'outgoing' };
      } else {
        gate = { disabled: true, reason: '你们当前不是好友，无法发送消息。', kind: 'not_friend' };
      }
    }
  } else {
    const role = normalizeRole(room.membership.role);
    if (room.status !== 'active') {
      gate = { disabled: true, reason: '群聊已解散。', kind: 'inactive' };
    } else if (isMuted(room.membership.muted_until)) {
      gate = { disabled: true, reason: '你已被禁言，暂时无法发送消息。', kind: 'muted' };
    } else if (room.mute_all && role === 'member') {
      gate = { disabled: true, reason: '全员禁言中，暂时无法发送消息。', kind: 'mute_all' };
    }
  }
  if (isProtocolBlocked(connection)) {
    gate = { disabled: true, reason: '当前客户端与服务版本不兼容，请更新后重试。', kind: 'protocol' };
  }

  useEffect(() => {
    if (!visible || !messages.data?.initialized || room.last_seq <= 0) return;
    void chatSession.markRead(room.id, room.last_seq).catch(() => {});
  }, [messages.data?.initialized, room.id, room.last_seq, visible]);

  useEffect(() => {
    if (room.type !== 'group') return;
    if (lastAclVersionRef.current === room.acl_version) return;
    lastAclVersionRef.current = room.acl_version;
    void refetchGroupInfo();
  }, [refetchGroupInfo, room.acl_version, room.type]);

  async function submit(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault();
    if (sendPending || gate.disabled) return;
    if (!draftEntry || draft.length === 0) {
      setLocalError('请输入消息。');
      return;
    }
    if (utf8ByteLength(draft) > MAX_MESSAGE_CONTENT_BYTES) {
      setLocalError('消息超过 64 KiB。');
      return;
    }
    setLocalError('');
    setSendPending(true);
    try {
      await chatSession.sendMessage(room.id, draft, 'text/plain', () => {
        const chat = useChatStore.getState();
        if (chat.drafts[room.id] === draftEntry) selectionRef.current = null;
        chat.clearDraft(room.id, draftEntry);
      });
    } catch (error) {
      setLocalError(errorText(error));
    } finally {
      setSendPending(false);
    }
  }

  async function retryRelationQueries() {
    if (directPeer.membersError) await directPeer.refetchMembers();
    await Promise.all([contacts.refetch(), requests.refetch(), blocks.refetch()]);
  }

  async function retryFailedGuards() {
    const failed = Object.values(guards).filter(guard =>
      guard.targetId === peerId && guard.blocksSending && guard.state === 'failed');
    for (const guard of failed) await retryGuard(guard.key, guard.segments);
  }

  async function unblockPeer() {
    if (!peerId || unblockPending) return;
    setUnblockPending(true);
    setLocalError('');
    const result = await runRelationWrite({
      key: `contact-unblock:${peerId}`,
      targetId: peerId,
      segments: ['blocks'],
      blocksSending: false,
      write: () => unblockContact(peerId),
    });
    setUnblockPending(false);
    if (!result.ok) setLocalError(errorText(result.error));
  }

  async function refreshGroupState() {
    if (gateRefreshPending) return;
    setGateRefreshPending(true);
    setLocalError('');
    try {
      await refreshSegments(['rooms']);
    } catch (error) {
      setLocalError(errorText(error));
    } finally {
      setGateRefreshPending(false);
    }
  }

  const showSidebar = !direct && room.status === 'active' && wideViewport;
  const infoLabel = direct ? '资料' : '群信息';

  function closeSidebar() {
    setSidebarOpen(false);
    infoButtonRef.current?.focus();
  }
  const gateAlert = gate.disabled;
  const dictation = useComposerDictation(room.id, user.id, textareaRef, composingRef, gate.disabled);

  function insertEmoji(value: string) {
    if (gate.disabled) return;
    const current = useChatStore.getState().drafts[room.id]?.text ?? '';
    const fallbackStart = textareaRef.current?.selectionStart ?? current.length;
    const fallbackEnd = textareaRef.current?.selectionEnd ?? current.length;
    const start = Math.min(selectionRef.current?.start ?? fallbackStart, current.length);
    const end = Math.min(selectionRef.current?.end ?? fallbackEnd, current.length);
    const next = `${current.slice(0, start)}${value}${current.slice(end)}`;
    const caret = start + value.length;
    useChatStore.getState().setDraft(room.id, next);
    selectionRef.current = { start: caret, end: caret };
    setTimeout(() => {
      const textarea = textareaRef.current;
      if (!textarea) return;
      textarea.focus();
      textarea.setSelectionRange(caret, caret);
    }, 0);
  }

  return (
    <section className="flex min-h-0 min-w-0 flex-1" aria-label={`与${room.type === 'group' ? '群聊' : '联系人'}的会话`}>
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <header data-workspace-heading="chat" className="flex h-16 shrink-0 items-center gap-2 border-b px-3 py-2 sm:h-(--workspace-heading-height) sm:gap-3 sm:px-6 min-[92.5rem]:h-[93px] min-[92.5rem]:gap-4 min-[92.5rem]:pl-7 min-[92.5rem]:pr-10">
        <Button type="button" variant="ghost" size="icon" className="h-11 w-11 sm:hidden" aria-label="返回会话列表" onClick={onBack}>
          <ArrowLeft aria-hidden="true" />
        </Button>
        {direct
          ? <UserAvatar profile={directPeer.profile.data} className="size-10 shrink-0 sm:size-11 min-[92.5rem]:size-12" />
          : <RoomAvatar room={room} className="size-10 shrink-0 sm:size-11 min-[92.5rem]:size-[60px]" />}
        <div className="flex min-w-0 flex-1 items-baseline gap-1 sm:gap-2">
          <h2 className="min-w-0 truncate text-base font-semibold sm:text-lg min-[92.5rem]:text-[26px]">
            <RoomTitle room={room} currentUserId={user.id} />
          </h2>
          {!direct && memberCountText && (
            <span className="min-w-0 shrink-0 text-sm text-muted-foreground min-[92.5rem]:text-[22px] min-[92.5rem]:text-foreground" aria-live="polite">
              {groupInfo.data ? "（" + groupInfo.data.memberCount + "）" : memberCountText}
            </span>
          )}
        </div>
        {room.status === 'active' && (gate.kind === 'ready' || gate.kind === 'muted' || gate.kind === 'mute_all') &&
          <div key={room.id} className="flex shrink-0 items-center">
            <StartRtcCall roomId={room.id} kind="audio" groupUserId={direct ? undefined : user.id} />
            <StartRtcCall roomId={room.id} kind="video" groupUserId={direct ? undefined : user.id} />
          </div>}
        <Button
          ref={infoButtonRef}
          type="button"
          variant="ghost"
          size="icon"
          className="size-11 shrink-0 text-muted-foreground [&_svg]:size-5 min-[92.5rem]:[&_svg]:size-7"
          aria-label={infoLabel}
          aria-expanded={showSidebar ? sidebarOpen : infoOpen}
          onClick={() => {
            if (showSidebar) setSidebarOpen(open => !open);
            else setInfoOpen(true);
          }}
        >
          <Info aria-hidden="true" />
        </Button>
      </header>
      {gate.kind !== 'protocol' && <ConnectionStatus className="shrink-0 border-b bg-muted/55 px-4 py-2" />}
      <MessageList key={room.id} roomId={room.id} currentUser={user} />
      {storageError && (
        <div className="px-4 pt-2">
          <Alert variant="destructive" role="alert">
            <AlertTitle>本地保存失败</AlertTitle>
            <AlertDescription className="flex items-center justify-between gap-2">
              {storageError}
              <Button type="button" variant="outline" className="h-11" onClick={() => useChatStore.getState().setStorageError(null)}>知道了</Button>
            </AlertDescription>
          </Alert>
        </div>
      )}
      {localError && (
        <div className="px-4 pt-2">
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法发送</AlertTitle>
            <AlertDescription>{localError}</AlertDescription>
          </Alert>
        </div>
      )}
      {gateAlert && (
        <div className="px-4 pt-2">
          <div
            id="composer-gate"
            role={gate.kind === 'error' || gate.kind === 'protocol' ? 'alert' : 'status'}
            className="flex flex-wrap items-center gap-2 rounded-xl border bg-muted/55 px-3 py-2 text-sm text-muted-foreground"
          >
            <span className="min-w-0 flex-1">{gate.reason}</span>
            {gate.kind === 'error' && (
              <Button type="button" variant="outline" className="h-11" onClick={() => void retryRelationQueries()}>
                重试
              </Button>
            )}
            {gate.kind === 'guard_failed' && (
              <Button type="button" variant="outline" className="h-11" onClick={() => void retryFailedGuards()}>
                重试刷新
              </Button>
            )}
            {gate.kind === 'blocked' && (
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={unblockPending}
                aria-busy={unblockPending}
                onClick={() => void unblockPeer()}
              >
                {unblockPending ? '正在更新…' : '移出黑名单'}
              </Button>
            )}
            {gate.kind === 'not_friend' && peerId && (
              <Button type="button" variant="outline" className="h-11" onClick={() => setAddFriendOpen(true)}>
                添加朋友
              </Button>
            )}
            {(gate.kind === 'muted' || gate.kind === 'mute_all') && (
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={gateRefreshPending}
                aria-busy={gateRefreshPending}
                onClick={() => void refreshGroupState()}
              >
                {gateRefreshPending ? '刷新中…' : '刷新状态'}
              </Button>
            )}
          </div>
        </div>
      )}
      <div className="shrink-0 border-t bg-background px-3 py-3 sm:px-6 min-[92.5rem]:py-[19px]">
        <ComposerDictationPreview controls={dictation} />
        <form className={dictation.available
          ? 'grid grid-cols-[44px_44px_44px_minmax(0,1fr)_auto] items-center gap-x-1 sm:gap-x-3'
          : 'grid grid-cols-[44px_44px_minmax(0,1fr)_auto] items-center gap-x-1 sm:gap-x-3'} onSubmit={event => void submit(event)}>
          <StickerPicker
            roomId={room.id}
            accountId={user.id}
            disabled={gate.disabled}
            onInsertEmoji={insertEmoji}
          />
          <AttachmentComposer roomId={room.id} accountId={user.id} disabled={gate.disabled} />
          {dictation.available && <ComposerDictationButton controls={dictation} disabled={gate.disabled} />}
          <Textarea
            ref={textareaRef}
            aria-label="输入消息"
            aria-describedby={gateAlert ? 'composer-gate' : undefined}
            placeholder={gate.disabled ? '当前无法发送消息' : '输入消息'}
            rows={1}
            className={`${dictation.available ? 'col-start-4' : 'col-start-3'} row-start-1 max-h-40 min-h-11 field-sizing-content resize-none rounded-[14px] px-3 disabled:opacity-100 sm:min-h-12 sm:px-4 min-[92.5rem]:min-h-[52px] min-[92.5rem]:text-xl`}
            value={draft}
            disabled={gate.disabled}
            onChange={event => {
              dictation.invalidate();
              useChatStore.getState().setDraft(room.id, event.target.value);
            }}
            onSelect={event => {
              dictation.select(event.currentTarget);
              selectionRef.current = {
                start: event.currentTarget.selectionStart,
                end: event.currentTarget.selectionEnd,
              };
            }}
            onBlur={event => {
              if (!event.relatedTarget?.closest('[data-dictation-actions]')) dictation.invalidate();
            }}
            onCompositionStart={() => {
              composingRef.current = true;
              dictation.invalidate();
            }}
            onCompositionEnd={() => { composingRef.current = false; }}
            onKeyDown={event => {
              if (dictation.keyDown(event)) return;
              if (event.key === 'Enter' && !event.shiftKey && !composingRef.current && !event.nativeEvent.isComposing) {
                event.preventDefault();
                void submit();
              }
            }}
          />
          <Button type="submit" className={`${dictation.available ? 'col-start-5' : 'col-start-4'} row-start-1 rounded-[14px] px-3 sm:h-[52px] xl:min-w-[94px] xl:text-xl`} disabled={sendPending || gate.disabled || draft.length === 0}>
            {sendPending ? '发送中…' : '发送'}
          </Button>
        </form>
      </div>
      </div>
      {showSidebar && sidebarOpen && (
        <GroupInfoSidebar room={room} currentUserId={user.id} onClose={closeSidebar} />
      )}
      {direct ? (
        <DirectInfoSheet
          open={infoOpen}
          onOpenChange={setInfoOpen}
          room={room}
          currentUserId={user.id}
          onRestoreFocus={() => infoButtonRef.current?.focus()}
        />
      ) : (
        <GroupInfoSheet
          open={!showSidebar && infoOpen}
          onOpenChange={setInfoOpen}
          room={room}
          currentUserId={user.id}
          onRestoreFocus={() => infoButtonRef.current?.focus()}
        />
      )}
      <AddFriendDialog open={addFriendOpen} onOpenChange={setAddFriendOpen} targetId={peerId || null} />
    </section>
  );
}

function useDocumentVisible() {
  const [visible, setVisible] = useState(() => document.visibilityState === 'visible');
  useEffect(() => {
    const update = () => setVisible(document.visibilityState === 'visible');
    document.addEventListener('visibilitychange', update);
    return () => document.removeEventListener('visibilitychange', update);
  }, []);
  return visible;
}

function useWideViewport() {
  const [wide, setWide] = useState(() => window.matchMedia('(min-width: 1280px)').matches);
  useEffect(() => {
    const media = window.matchMedia('(min-width: 1280px)');
    const update = () => setWide(media.matches);
    update();
    media.addEventListener('change', update);
    return () => media.removeEventListener('change', update);
  }, []);
  return wide;
}
