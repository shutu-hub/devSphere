import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type UIEvent,
} from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useQueryClient } from '@tanstack/react-query';
import { ArrowDown, LoaderCircle, MessageCircle } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import type { MessageView } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Bubble, BubbleContent } from '../../shared/ui/bubble';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { Message, MessageAvatar, MessageContent, MessageFooter, MessageHeader } from '../../shared/ui/message';
import { chatSession } from './session-runtime';
import { useMessages, useProfile } from './queries';
import { useChatStore } from './chat-store';
import { codeText, errorText, messageItemKey, timeText } from './format';
import { UserAvatar } from '@/shared/components/user-avatar';
import { pendingForRoom, type PendingRecord } from './model/pending';
import { chatKeys } from './query-keys';
import { parseMessageContent, RTC_CALL_SUMMARY_CONTENT_TYPE } from '../../shared/lib/file-content';
import { FileMessageContent } from '../files/file-message';
import { StickerFavoriteAction } from '../stickers/sticker-favorite-action';

type Item =
  | { key: string; kind: 'message'; message: MessageView; senderId: string }
  | { key: string; kind: 'pending'; record: PendingRecord; senderId: string };

type Group = { key: string; senderId: string; items: Item[] };
type TimelineRow =
  | (Item & { showAvatar: boolean; endsGroup: boolean })
  | { key: string; kind: 'time'; timestamp: string };

const MAX_GROUP_ITEMS = 4;
const MESSAGE_TIME_GAP = 5 * 60_000;

function itemTime(item: Item): string {
  return item.kind === 'message' ? item.message.created_at : item.record.createdAt;
}

function VirtualSlot({
  index,
  start,
  spacing,
  measureElement,
  children,
}: {
  index: number;
  start: number;
  spacing: string;
  measureElement: (element: HTMLDivElement | null) => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    element.style.transform = `translateY(${start}px)`;
    measureElement(element);
  }, [measureElement, start]);
  return (
    <div ref={ref} data-index={index} className={`absolute top-0 left-0 w-full px-3 sm:px-6 ${spacing}`}>
      {children}
    </div>
  );
}

function MessageRow({
  message,
  currentUser,
  showAvatar,
}: {
  message: MessageView;
  currentUser: AuthUser;
  showAvatar: boolean;
}) {
  const own = message.sender_id === currentUser.id;
  const isCallSummary = message.content_type === RTC_CALL_SUMMARY_CONTENT_TYPE;
  const profile = useProfile(own || isCallSummary ? '' : message.sender_id);
  const actor = own ? currentUser : profile.data;
  const [recallError, setRecallError] = useState('');
  const recalled = Boolean(message.recalled_at);
  const senderName = actor?.display_name || actor?.username || '…';
  const queryClient = useQueryClient();
  const parsed = useMemo(
    () => recalled ? null : parseMessageContent(message.content_type, message.content),
    [message.content, message.content_type, recalled],
  );
  const stickerFavoriteFileId = parsed?.kind === 'file' && parsed.contentType === 'sticker' && !recalled
    ? parsed.fileId
    : null;

  useEffect(() => {
    if (!recalled) return;
    queryClient.removeQueries({ queryKey: chatKeys.fileMessagePrefix(message.room_id, message.id) });
  }, [message.id, message.room_id, queryClient, recalled]);

  if (isCallSummary) {
    return (
      <div tabIndex={-1} data-message-id={message.id} className="flex justify-center rounded-md focus-visible:ring-2 focus-visible:ring-ring">
        <span className="rounded-md bg-muted px-3 py-1 text-sm text-foreground">
          {parsed?.kind === 'call-summary' ? parsed.text : '消息已撤回'}
          <time className="sr-only" dateTime={message.created_at}>{timeText(message.created_at)}</time>
        </span>
      </div>
    );
  }

  async function recall() {
    setRecallError('');
    try {
      await chatSession.recallMessage(message.room_id, message.id);
    } catch (error) {
      setRecallError(errorText(error));
    }
  }

  return (
    <Message align={own ? 'end' : 'start'} tabIndex={-1} className="gap-2 focus-visible:ring-2 focus-visible:ring-ring sm:gap-4" data-message-id={message.id}>
        <MessageAvatar className="w-10 self-start group-has-data-[slot=message-footer]/message:translate-y-0 group-data-[align=start]/message:xl:mt-3 xl:w-[58px]">
          {showAvatar && <UserAvatar profile={actor ?? null} className="size-10 min-[92.5rem]:size-[58px]" />}
        </MessageAvatar>
        <MessageContent className="gap-1">
          <MessageHeader className={own || !showAvatar ? "sr-only" : "gap-2 px-0 font-normal min-[92.5rem]:text-lg"}>
            <span>{own ? '你' : senderName}</span>
            <time className="sr-only" dateTime={message.created_at}>{timeText(message.created_at)}</time>
          </MessageHeader>
          <Bubble align={own ? 'end' : 'start'} variant="muted" className={own && !recalled ? "[--muted:var(--accent)]" : undefined}>
            {recalled ? (
              <BubbleContent className="whitespace-pre-wrap rounded-2xl px-4 py-2.5 text-base min-[92.5rem]:rounded-[22px] min-[92.5rem]:px-[22px] min-[92.5rem]:py-[15px] min-[92.5rem]:text-2xl">消息已撤回</BubbleContent>
            ) : parsed?.kind === 'file' ? (
              <FileMessageContent
                message={message}
                contentType={parsed.contentType}
                fileId={parsed.fileId}
              />
            ) : (
              <BubbleContent className="whitespace-pre-wrap rounded-2xl px-4 py-2.5 text-base min-[92.5rem]:rounded-[22px] min-[92.5rem]:px-[22px] min-[92.5rem]:py-[15px] min-[92.5rem]:text-2xl">
                {parsed?.kind === 'text'
                  ? parsed.text
                  : parsed?.kind === 'unsupported'
                    ? '暂不支持的消息'
                    : '消息内容无法显示'}
              </BubbleContent>
            )}
          </Bubble>
          {(own && !recalled) || recallError || stickerFavoriteFileId ? (
            <MessageFooter className={
              recallError || stickerFavoriteFileId ? 'flex-wrap gap-2' :
                'absolute -bottom-8 z-10 gap-2 rounded-md bg-background p-0 opacity-0 group-hover/message:opacity-100 group-focus-within/message:opacity-100'
            }>
              {stickerFavoriteFileId && (
                <StickerFavoriteAction fileId={stickerFavoriteFileId} messageId={message.id} />
              )}
              {own && !recalled && (
                <Button type="button" variant="ghost" size="sm" className="h-11 min-w-11 px-0" onClick={() => void recall()}>
                  撤回
                </Button>
              )}
              {recallError && <span role="alert" className="text-xs text-destructive">{recallError}</span>}
            </MessageFooter>
          ) : null}
        </MessageContent>
    </Message>
  );
}

function PendingRow({
  record,
  currentUser,
  showAvatar,
}: {
  record: PendingRecord;
  currentUser: AuthUser;
  showAvatar: boolean;
}) {
  const [statusBusy, setStatusBusy] = useState(false);
  const [statusMessage, setStatusMessage] = useState('');
  const parsed = parseMessageContent(String(record.contentType), record.content);
  const preview = parsed.kind === 'text' && parsed.text.length > 0
    ? parsed.text
    : parsed.kind === 'file'
      ? parsed.contentType === 'image' ? '图片消息' : parsed.contentType === 'sticker' ? '表情' : '文件消息'
      : record.errorCode === 'invalid_content_type' || record.errorCode === 'invalid_content'
        ? '消息内容无法显示'
        : parsed.kind === 'unsupported' ? '暂不支持的消息' : '消息内容无法显示';
  const label = record.status === 'sending' ? '发送中…'
    : record.status === 'acked' ? '已接受'
      : record.status === 'unknown' ? '待确认' : '发送失败';
  const detail = record.status === 'unknown' || record.status === 'failed'
    ? codeText(record.errorCode, record.errorMessage)
    : '';
  function retry() {
    setStatusMessage('');
    void chatSession.retryPending(record.roomId, record.clientMsgId).catch(error => {
      useChatStore.getState().setStorageError(errorText(error));
    });
  }
  async function check() {
    setStatusBusy(true);
    setStatusMessage('');
    try {
      setStatusMessage(await chatSession.checkPending(record.roomId, record.clientMsgId));
    } catch (error) {
      setStatusMessage(`无法确认发送结果。${errorText(error)}`);
    } finally {
      setStatusBusy(false);
    }
  }
  function remove() {
    void chatSession.removePending(record.roomId, record.clientMsgId).catch(error => {
      useChatStore.getState().setStorageError(errorText(error));
    });
  }
  return (
    <Message align="end" data-client-msg-id={record.clientMsgId}>
        <MessageAvatar>{showAvatar && <UserAvatar profile={currentUser} className="size-8" />}</MessageAvatar>
        <MessageContent>
          <MessageHeader className="gap-2">
            <span>你</span>
            <time dateTime={record.createdAt}>{timeText(record.createdAt)}</time>
          </MessageHeader>
          <Bubble align="end" variant="secondary">
            <BubbleContent className="whitespace-pre-wrap rounded-2xl px-4 py-2.5 text-base min-[92.5rem]:rounded-[22px] min-[92.5rem]:px-[22px] min-[92.5rem]:py-[15px] min-[92.5rem]:text-2xl">{preview}</BubbleContent>
          </Bubble>
          <MessageFooter className="flex-wrap gap-2">
            <span className="flex items-center gap-1" role="status">
              {record.status === 'sending' && (
                <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              )}
              {label}
            </span>
            {detail && <span className="text-xs text-muted-foreground">{detail}</span>}
            {statusMessage && <span className="text-xs text-muted-foreground" role="status">{statusMessage}</span>}
            {(record.status === 'unknown' || record.status === 'acked') && (
              <Button type="button" variant="ghost" size="sm" disabled={statusBusy} onClick={() => void check()}>
                {statusBusy ? '确认中…' : '检查发送结果'}
              </Button>
            )}
            {record.status === 'unknown' && (
              <Button type="button" variant="outline" size="sm" className="h-11 min-w-11" disabled={statusBusy} onClick={retry}>
                重试
              </Button>
            )}
            {(record.status === 'unknown' || record.status === 'failed') && (
              <Button type="button" variant="ghost" size="sm" className="h-11 min-w-11" onClick={remove}>
                移除
              </Button>
            )}
          </MessageFooter>
        </MessageContent>
    </Message>
  );
}

export function MessageList({
  roomId,
  currentUser,
}: {
  roomId: string;
  currentUser: AuthUser;
}) {
  const query = useMessages(roomId);
  const pendingState = useChatStore(state => state.pending);
  const pending = useMemo(() => pendingForRoom(pendingState, roomId), [pendingState, roomId]);
  const parentRef = useRef<HTMLDivElement>(null);
  const hasScrolledRef = useRef(false);
  const atBottomRef = useRef(true);
  const loadingOlderRef = useRef(false);
  const previousFirstIdRef = useRef<string | null>(null);
  const breakBeforeRef = useRef<Set<string>>(new Set());
  const [atBottom, setAtBottom] = useState(true);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [olderError, setOlderError] = useState('');
  const canvasRef = useRef<HTMLDivElement>(null);
  const jump = useChatStore(state => state.jumpToMessage);

  const items = useMemo<Item[]>(() => {
    const data = query.data;
    if (!data) return [];
    const result: Item[] = [];
    for (const id of data.orderedIds) {
      const message = data.byId[id];
      if (message) result.push({ key: messageItemKey(message), kind: 'message', message, senderId: message.sender_id });
    }
    for (const record of pending) {
      result.push({ key: `pending:${record.clientMsgId}`, kind: 'pending', record, senderId: currentUser.id });
    }
    return result;
  }, [currentUser.id, pending, query.data]);

  const groups = useMemo<Group[]>(() => {
    const firstMessage = items.find(item => item.kind === 'message');
    const firstMessageId = firstMessage?.kind === 'message' ? firstMessage.message.id : null;
    const previousFirstId = previousFirstIdRef.current;
    if (firstMessageId && previousFirstId && firstMessageId !== previousFirstId) {
      const stillPresent = items.some(item => item.kind === 'message' && item.message.id === previousFirstId);
      if (stillPresent) breakBeforeRef.current.add(previousFirstId);
    }
    previousFirstIdRef.current = firstMessageId;
    const result: Group[] = [];
    for (const item of items) {
      const forcedBreak = item.kind === 'message' && breakBeforeRef.current.has(item.message.id);
      const current = result[result.length - 1];
      const previous = current?.items.at(-1);
      const timeGap = previous ? Date.parse(itemTime(item)) - Date.parse(itemTime(previous)) : 0;
      if (!current || current.senderId !== item.senderId || forcedBreak || timeGap >= MESSAGE_TIME_GAP || current.items.length >= MAX_GROUP_ITEMS) {
        result.push({ key: `group:${item.key}`, senderId: item.senderId, items: [item] });
      } else {
        current.items.push(item);
      }
    }
    return result;
  }, [items]);

  // Key messages independently from time separators. A separator can disappear
  // at a page boundary without changing the measured origin of a message row.
  const hasMoreOlder = query.data?.hasMoreOlder ?? false;
  const rows = useMemo<TimelineRow[]>(() => groups.flatMap((group, index) => {
    const timestamp = itemTime(group.items[0]);
    const previous = groups[index - 1]?.items.at(-1);
    const result: TimelineRow[] = [];
    // Display a leading separator once the start of the visible history is known.
    // While an older page remains, keep its first message as the anchor at offset zero.
    const showTime = previous
      ? Date.parse(timestamp) - Date.parse(itemTime(previous)) >= MESSAGE_TIME_GAP
      : !hasMoreOlder;
    if (showTime) {
      result.push({ kind: 'time', key: `time:${group.key}`, timestamp });
    }
    group.items.forEach((item, itemIndex) => result.push({
      ...item, showAvatar: itemIndex === 0, endsGroup: itemIndex === group.items.length - 1,
    }));
    return result;
  }), [groups, hasMoreOlder]);

  // @tanstack/react-virtual exposes imperative measurement APIs; React Compiler skips this hook by design.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: index => rows[index]?.kind === 'time' ? 48 : 72,
    overscan: 4,
    getItemKey: index => rows[index]?.key ?? index,
    anchorTo: 'end',
    followOnAppend: true,
    scrollEndThreshold: 80,
  });
  const totalSize = virtualizer.getTotalSize();
  useLayoutEffect(() => {
    if (canvasRef.current) canvasRef.current.style.height = `${totalSize}px`;
  }, [totalSize]);

  const scrollToBottom = useCallback(() => {
    virtualizer.scrollToEnd();
  }, [virtualizer]);

  useLayoutEffect(() => {
    if (rows.length === 0) return;
    if (jump?.roomId === roomId) {
      const { messageId } = jump;
      const index = rows.findIndex(row => row.kind === 'message' && row.message.id === messageId);
      if (index >= 0) {
        hasScrolledRef.current = true;
        atBottomRef.current = false;
        virtualizer.scrollToIndex(index, { align: 'center' });
        let attempts = 0;
        let frame = requestAnimationFrame(focusTarget);
        function focusTarget() {
          const item = parentRef.current?.querySelector<HTMLElement>(`[data-message-id="${messageId}"]`);
          if (!item && attempts++ < 8) {
            frame = requestAnimationFrame(focusTarget);
            return;
          }
          item?.focus({ preventScroll: true });
          setAtBottom(false);
          if (useChatStore.getState().jumpToMessage === jump) useChatStore.getState().setJumpToMessage(null);
        }
        return () => cancelAnimationFrame(frame);
      }
    }
    if (!hasScrolledRef.current) {
      hasScrolledRef.current = true;
      scrollToBottom();
    }
  }, [rows, virtualizer, scrollToBottom, jump, roomId]);

  async function requestOlder() {
    const data = query.data;
    if (!data?.initialized || !data.hasMoreOlder || loadingOlderRef.current) return;
    const parent = parentRef.current;
    if (!parent || parent.scrollTop > 160) return;
    loadingOlderRef.current = true;
    setLoadingOlder(true);
    setOlderError('');
    try {
      await chatSession.loadOlder(roomId);
    } catch (error) {
      setOlderError(errorText(error));
    } finally {
      loadingOlderRef.current = false;
      setLoadingOlder(false);
    }
  }

  function onScroll(event: UIEvent<HTMLDivElement>) {
    const parent = event.currentTarget;
    const bottom = parent.scrollHeight - parent.scrollTop - parent.clientHeight < 80;
    if (bottom !== atBottomRef.current) {
      atBottomRef.current = bottom;
      setAtBottom(bottom);
    }
    if (parent.scrollTop <= 160) void requestOlder();
  }

  if (!query.data?.initialized) {
    if (query.isError) {
      return (
        <div className="flex min-h-0 flex-1 flex-col p-4">
          <Alert variant="destructive" role="alert">
            <AlertTitle>消息不可用</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {errorText(query.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void query.refetch()}>重试</Button>
            </AlertDescription>
          </Alert>
        </div>
      );
    }
    return (
      <div className="flex min-h-0 flex-1 items-center justify-center p-6 text-sm text-muted-foreground" role="status">
        <LoaderCircle className="mr-2 size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        正在加载消息…
      </div>
    );
  }

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {olderError && (
        <Alert variant="destructive" role="alert" className="absolute top-2 left-2 right-2 z-10">
          <AlertTitle>无法加载更早消息</AlertTitle>
          <AlertDescription className="flex items-center justify-between gap-2">
            {olderError}
            <Button type="button" variant="outline" className="h-11" onClick={() => void requestOlder()}>重试</Button>
          </AlertDescription>
        </Alert>
      )}
      {loadingOlder && (
        <div className="absolute top-2 left-2 z-10 rounded-md bg-background/90 px-2 py-1 text-xs text-muted-foreground" role="status">
          <LoaderCircle className="mr-1 inline size-3 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载更早消息…
        </div>
      )}
      {rows.length === 0 ? (
        <Empty className="flex-1">
          <EmptyHeader>
            <EmptyMedia variant="icon"><MessageCircle aria-hidden="true" /></EmptyMedia>
            <EmptyTitle>还没有消息</EmptyTitle>
          </EmptyHeader>
        </Empty>
      ) : (
        <div
          ref={parentRef}
          className="min-h-0 flex-1 overflow-y-auto"
          onScroll={onScroll}
          role="log"
          aria-label="消息列表"
        >
          <div ref={canvasRef} className="relative">
            {virtualizer.getVirtualItems().map(virtualItem => {
              const row = rows[virtualItem.index];
              if (!row) return null;
              return (
                <VirtualSlot
                  key={row.key}
                  index={virtualItem.index}
                  start={virtualItem.start}
                  spacing={row.kind === 'time' ? '' : row.endsGroup ? 'pb-4 xl:pb-6' : 'pb-2'}
                  measureElement={virtualizer.measureElement}
                >
                  {row.kind === 'time' ? (
                    <time className="block pt-4 pb-3 text-center text-sm text-muted-foreground xl:text-lg" dateTime={row.timestamp}>
                      {timeText(row.timestamp)}
                    </time>
                  ) : row.kind === 'message' ? (
                    <MessageRow message={row.message} currentUser={currentUser} showAvatar={row.showAvatar} />
                  ) : (
                    <PendingRow record={row.record} currentUser={currentUser} showAvatar={row.showAvatar} />
                  )}
                </VirtualSlot>
              );
            })}
          </div>
        </div>
      )}
      {!atBottom && rows.length > 0 && (
        <Button
          type="button"
          variant="secondary"
          size="icon"
          className="absolute right-4 bottom-4 h-11 w-11"
          aria-label="跳到最新消息"
          onClick={scrollToBottom}
        >
          <ArrowDown aria-hidden="true" />
        </Button>
      )}
    </div>
  );
}
