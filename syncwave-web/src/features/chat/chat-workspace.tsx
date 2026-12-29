import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { LoaderCircle, MessageCircle, MoreHorizontal, Pin, SquarePen } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import type { RoomSummary } from '../../shared/api/chat-types';
import { cn } from '../../shared/lib/utils';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '../../shared/ui/dropdown-menu';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { useChatStore } from './chat-store';
import { useRooms } from './queries';
import { errorText, previewText, timeText } from './format';
import { sortRoomDirectory } from './model/rooms';
import { UserAvatar } from '@/shared/components/user-avatar';
import { RoomTitle, useDirectPeer } from './chat-parts';
import { ChatPanel } from './chat-panel';
import { NewRoomDialog } from './new-room-dialog';
import { chatSession } from './session-runtime';
import { RoomAvatar } from '../files/room-avatar';

function RoomRow({
  room,
  currentUser,
  selected,
  onSelect,
}: {
  room: RoomSummary;
  currentUser: AuthUser;
  selected: boolean;
  onSelect: () => void;
}) {
  const peer = useDirectPeer(room, currentUser.id);
  const pinState = useChatStore(state => state.pinStates[room.id]);
  const rowRef = useRef<HTMLDivElement>(null);
  const pinTriggerRef = useRef<HTMLButtonElement>(null);
  const [refreshing, setRefreshing] = useState(false);
  const titleId = `room-title-${room.id}`;
  const pinned = room.membership.pinned;
  const active = room.status === 'active';

  useLayoutEffect(() => () => {
    const activeElement = document.activeElement;
    if (activeElement && rowRef.current?.contains(activeElement)) {
      const fallback = document.getElementById('conversation-title');
      if (fallback instanceof HTMLElement) fallback.focus();
    }
  }, []);

  function restoreFocusIfLost() {
    requestAnimationFrame(() => {
      const activeElement = document.activeElement;
      if (!activeElement || activeElement === document.body) {
        const fallback = pinTriggerRef.current?.isConnected
          ? pinTriggerRef.current
          : document.getElementById('conversation-title');
        if (fallback instanceof HTMLElement) fallback.focus();
      }
    });
  }

  async function togglePin(desiredPinned: boolean) {
    const store = useChatStore.getState();
    if (store.pinStates[room.id]?.state === 'pending') return;
    const generation = store.pending.generation;
    store.setPinPending(room.id, desiredPinned);
    restoreFocusIfLost();
    try {
      const result = await chatSession.setRoomPin(room.id, desiredPinned);
      if (useChatStore.getState().pending.generation !== generation) return;
      if (result.refreshError) {
        const detail = errorText(result.refreshError);
        useChatStore.getState().setPinFailed(
          room.id,
          desiredPinned,
          result.applied
            ? `已更新，但会话列表尚未同步：${detail}`
            : `操作已提交，但会话列表尚未同步：${detail}`,
          false,
        );
      } else {
        useChatStore.getState().clearPinState(room.id);
      }
      restoreFocusIfLost();
    } catch (error) {
      if (useChatStore.getState().pending.generation !== generation) return;
      useChatStore.getState().setPinFailed(room.id, desiredPinned, errorText(error), true);
      restoreFocusIfLost();
    }
  }

  async function refreshRooms() {
    if (refreshing) return;
    const generation = useChatStore.getState().pending.generation;
    setRefreshing(true);
    try {
      await chatSession.confirmAuthoritative(['rooms']);
      if (useChatStore.getState().pending.generation !== generation) return;
      useChatStore.getState().clearPinState(room.id);
      restoreFocusIfLost();
    } catch (error) {
      if (useChatStore.getState().pending.generation !== generation) return;
      const current = useChatStore.getState().pinStates[room.id];
      const desired = current?.desiredPinned ?? pinned;
      const canRetry = current?.state === 'failed' ? current.canRetry : true;
      useChatStore.getState().setPinFailed(room.id, desired, `刷新失败：${errorText(error)}`, canRetry);
      restoreFocusIfLost();
    } finally {
      setRefreshing(false);
    }
  }

  return (
    <div ref={rowRef} className="flex flex-col" data-room-id={room.id}>
      <div className="group/room relative">
        <Button
          type="button"
          variant={selected ? 'secondary' : 'ghost'}
          aria-current={selected ? 'page' : undefined}
          className="h-[68px] w-full min-w-0 justify-start gap-3 rounded-xl px-3 text-left shadow-none min-[92.5rem]:h-[94px] min-[92.5rem]:gap-4 min-[92.5rem]:rounded-2xl"
          onClick={onSelect}
        >
          {room.type === 'group'
            ? <RoomAvatar room={room} className="size-11 shrink-0 min-[92.5rem]:size-14" />
            : <UserAvatar profile={peer.profile.data} className="size-11 shrink-0 min-[92.5rem]:size-14" />}
          <span className="flex min-w-0 flex-1 flex-col gap-1">
            <span className="flex min-w-0 items-center gap-2">
              {pinned && (
                <span className="flex shrink-0 items-center">
                  <Pin className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  <span className="sr-only">已置顶</span>
                </span>
              )}
              <RoomTitle id={titleId} room={room} currentUserId={currentUser.id} className="min-w-0 flex-1 text-[15px] font-semibold min-[92.5rem]:text-xl" />
              <time dateTime={room.last_activity_at} className="shrink-0 text-sm font-normal text-muted-foreground">{timeText(room.last_activity_at)}</time>
            </span>
            <span className="flex min-w-0 items-center gap-2 text-sm text-muted-foreground min-[92.5rem]:text-base">
              <span className="min-w-0 flex-1 truncate">{previewText(room)}</span>
              {room.has_unread && <span role="img" aria-label="有未读消息" className="mr-1 size-3 shrink-0 rounded-full bg-primary" />}
            </span>
          </span>
        </Button>
        {active && (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                ref={pinTriggerRef}
                type="button"
                variant="ghost"
                size="icon"
                className="absolute right-1 top-1/2 h-11 w-11 -translate-y-1/2 bg-background opacity-0 focus-visible:opacity-100 group-hover/room:opacity-100 data-[state=open]:opacity-100"
                aria-label={`会话操作，${pinned ? '已置顶' : '未置顶'}`}
                aria-describedby={titleId}
              >
                <MoreHorizontal aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem
                disabled={pinState?.state === 'pending'}
                onSelect={() => void togglePin(!pinned)}
              >
                {pinned ? '取消置顶' : '置顶会话'}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>
      {pinState && (
        <div className="px-3 pb-2">
          {pinState.state === 'pending' ? (
            <p className="flex items-center gap-1.5 text-xs text-muted-foreground" role="status">
              <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              正在更新置顶…
            </p>
          ) : (
            <div className="flex flex-col gap-1" role="alert">
              <p className="break-words text-xs text-destructive">{pinState.message}</p>
              <div className="flex flex-wrap gap-2">
                {pinState.canRetry && (
                  <Button
                    type="button"
                    variant="outline"
                    className="h-11"
                    onClick={() => void togglePin(pinState.desiredPinned)}
                  >
                    重试
                  </Button>
                )}
                <Button
                  type="button"
                  variant="outline"
                  className="h-11"
                  disabled={refreshing}
                  aria-busy={refreshing}
                  onClick={() => void refreshRooms()}
                >
                  {refreshing ? '刷新中…' : '刷新'}
                </Button>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function ChatWorkspace({ user }: { user: AuthUser }) {
  const roomsQuery = useRooms();
  const selectedRoomId = useChatStore(state => state.selectedRoomId);
  const directoryComplete = useChatStore(state => state.directoryComplete);
  const [newRoomOpen, setNewRoomOpen] = useState(false);
  const newRoomHeaderRef = useRef<HTMLButtonElement>(null);
  const newRoomReturnFocusRef = useRef<HTMLButtonElement | null>(null);
  const conversationTitleRef = useRef<HTMLHeadingElement>(null);
  const rooms = useMemo(() => roomsQuery.data ?? {}, [roomsQuery.data]);
  const orderedRooms = useMemo(
    () => sortRoomDirectory(Object.values(rooms), directoryComplete),
    [rooms, directoryComplete],
  );
  const selectedRoom = selectedRoomId ? rooms[selectedRoomId] : undefined;

  function openNewRoom(target: HTMLButtonElement) {
    newRoomReturnFocusRef.current = target;
    setNewRoomOpen(true);
  }

  function restoreNewRoomFocus() {
    const target = newRoomReturnFocusRef.current;
    if (target?.isConnected) {
      target.focus();
      return;
    }
    newRoomHeaderRef.current?.focus();
  }

  useEffect(() => {
    if (roomsQuery.isSuccess && selectedRoomId && !rooms[selectedRoomId]) {
      useChatStore.getState().setSelectedRoom(null);
      requestAnimationFrame(() => {
        const active = document.activeElement;
        if (!active || active === document.body || !document.body.contains(active)) {
          conversationTitleRef.current?.focus();
        }
      });
    }
  }, [rooms, roomsQuery.isSuccess, selectedRoomId]);

  return (
    <div className="flex min-h-0 min-w-0 flex-1">
      <aside
        className={cn(
          'min-h-0 w-full min-w-0 shrink-0 flex-col border-r bg-background sm:flex sm:w-(--conversation-directory-width)',
          selectedRoomId ? 'hidden sm:flex' : 'flex',
        )}
        aria-labelledby="conversation-title"
      >
        <div data-workspace-heading="conversations" className="flex h-16 shrink-0 items-center justify-between gap-2 border-b px-5 sm:h-(--workspace-heading-height) min-[92.5rem]:h-[88px] min-[92.5rem]:px-6">
          <h1 id="conversation-title" ref={conversationTitleRef} tabIndex={-1} className="text-xl font-semibold tracking-tight focus-visible:outline-ring min-[92.5rem]:text-[26px]">消息</h1>
          <Button
            ref={newRoomHeaderRef}
            type="button"
            variant="ghost"
            size="icon"
            className="size-11 [&_svg]:size-5 min-[92.5rem]:[&_svg]:size-6"
            aria-label="新建会话"
            onClick={event => openNewRoom(event.currentTarget)}
          >
            <SquarePen aria-hidden="true" />
          </Button>
        </div>
        {roomsQuery.isPending && (
          <div className="flex items-center gap-2 p-4 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载会话…
          </div>
        )}
        {roomsQuery.isError && (
          <div className="p-4">
            <Alert variant="destructive" role="alert">
              <AlertTitle>会话列表不可用</AlertTitle>
              <AlertDescription className="flex flex-col items-start gap-2">
                {errorText(roomsQuery.error)}
                <Button type="button" variant="outline" className="h-11" onClick={() => void roomsQuery.refetch()}>
                  重试
                </Button>
              </AlertDescription>
            </Alert>
          </div>
        )}
        {roomsQuery.isSuccess && orderedRooms.length === 0 && (
          <Empty className="flex-1">
            <EmptyHeader>
              <EmptyMedia variant="icon"><MessageCircle aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>暂无会话</EmptyTitle>
            </EmptyHeader>
            <EmptyContent>
              <Button type="button" variant="outline" className="h-11" onClick={event => openNewRoom(event.currentTarget)}>
                新建会话
              </Button>
            </EmptyContent>
          </Empty>
        )}
        {roomsQuery.isSuccess && orderedRooms.length > 0 && (
          <div className="min-h-0 flex-1 overflow-y-auto">
            <div className="flex flex-col gap-1 px-2.5 py-2 min-[92.5rem]:gap-2 min-[92.5rem]:pt-1">
              {orderedRooms.map(room => (
                <RoomRow
                  key={room.id}
                  room={room}
                  currentUser={user}
                  selected={room.id === selectedRoomId}
                  onSelect={() => useChatStore.getState().setSelectedRoom(room.id)}
                />
              ))}
            </div>
          </div>
        )}
      </aside>
      <main className={cn('flex min-h-0 min-w-0 flex-1 flex-col', selectedRoomId ? 'flex' : 'hidden sm:flex')}>
        {selectedRoom ? (
          <ChatPanel
            key={selectedRoom.id}
            user={user}
            room={selectedRoom}
            onBack={() => useChatStore.getState().setSelectedRoom(null)}
          />
        ) : (
          <Empty className="flex-1">
            <EmptyHeader>
              <EmptyMedia variant="icon"><MessageCircle aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>选择一个会话</EmptyTitle>
            </EmptyHeader>
          </Empty>
        )}
      </main>
      <NewRoomDialog
        open={newRoomOpen}
        onOpenChange={setNewRoomOpen}
        currentUserId={user.id}
        onRestoreFocus={restoreNewRoomFocus}
      />
    </div>
  );
}
