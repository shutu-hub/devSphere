import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { ImageOff, LoaderCircle, Plus, Smile } from 'lucide-react';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { Input } from '../../shared/ui/input';
import { Popover, PopoverContent, PopoverTrigger } from '../../shared/ui/popover';
import { Progress } from '../../shared/ui/progress';
import { canonicalFileContent } from '../../shared/lib/file-content';
import type { StickerFavoriteView } from '../../shared/api/chat-types';
import { errorText } from '../chat/format';
import { useStickerFavorites } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import { chatKeys } from '../chat/query-keys';
import { useFileImage } from '../files/use-file-image';
import { useFileUpload } from '../files/use-file-upload';
import { EMOJI_CATEGORIES, emojiName, searchEmoji } from './emoji-data';
import { StickerCatalogPanel } from './sticker-catalog-panel';
import {
  loadRecentStickers, recordRecentSticker, removeRecentSticker,
  type RecentStickerEntry,
} from './recent-store';

type PickerTab = 'mine' | 'recent' | 'emoji' | 'catalog';
const PICKER_TABS = [
  ['mine', '我的表情'],
  ['recent', '最近使用'],
  ['emoji', 'Emoji'],
  ['catalog', '套装'],
] as const;
type RecentState = {
  accountId: string | null;
  status: 'loading' | 'ready' | 'error';
  items: RecentStickerEntry[];
};
type FavoriteUploadState = {
  uploadId: string;
  fileId: string;
  status: 'confirmed' | 'sync_pending' | 'failed';
  message: string;
};

function StickerImageTile({
  fileId,
  label,
  sendLabel,
  removeLabel,
  allowSendWhenUnavailable,
  sending,
  onSend,
  onRemove,
  catalog = false,
}: {
  fileId: string;
  label: string;
  sendLabel: string;
  removeLabel: string;
  allowSendWhenUnavailable: boolean;
  sending: boolean;
  onSend: () => void;
  onRemove: () => void;
  catalog?: boolean;
}) {
  const image = useFileImage({
    fileId,
    context: { kind: catalog ? 'sticker_pack' : 'sticker_favorite' },
    variant: 'thumbnail',
    enabled: true,
  });
  const unavailable = image.status === 'error';
  const sendDisabled = sending || (!allowSendWhenUnavailable && image.status !== 'ready');
  const ariaLabel = sending
    ? `${sendLabel}：${label}（发送中）`
    : unavailable && !allowSendWhenUnavailable
      ? `${label}（不可用）`
      : unavailable
        ? `${sendLabel}：${label}（缩略图不可用）`
        : `${sendLabel}：${label}`;
  return (
    <div className="flex min-w-0 flex-col items-stretch gap-1" data-sticker-file-id={fileId}>
      <button
        type="button"
        className="flex h-20 w-full items-center justify-center overflow-hidden rounded-md border bg-muted p-1 outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-60"
        aria-label={ariaLabel}
        disabled={sendDisabled}
        onClick={onSend}
      >
        {sending || image.status === 'loading' || image.status === 'idle' ? (
          <LoaderCircle className="size-4 animate-spin text-muted-foreground motion-reduce:animate-none" aria-hidden="true" />
        ) : image.status === 'error' ? (
          <span className="flex flex-col items-center gap-1 text-[11px] text-muted-foreground">
            <ImageOff aria-hidden="true" className="size-4" />
            不可用
          </span>
        ) : (
          <img src={image.url} alt="" className="size-full object-contain" draggable={false} />
        )}
      </button>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="h-11 min-w-11 w-full text-xs"
        aria-label={removeLabel}
        disabled={sending}
        onClick={onRemove}
      >
        移除
      </Button>
    </div>
  );
}

export function StickerPicker({
  roomId,
  accountId,
  disabled,
  onInsertEmoji,
}: {
  roomId: string;
  accountId: string;
  disabled: boolean;
  onInsertEmoji: (value: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<PickerTab>('mine');
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState('all');
  const [sendingId, setSendingId] = useState<string | null>(null);
  const [surfaceError, setSurfaceError] = useState('');
  const [removeTarget, setRemoveTarget] = useState<string | null>(null);
  const [removePending, setRemovePending] = useState(false);
  const [removeError, setRemoveError] = useState('');
  const triggerRef = useRef<HTMLButtonElement>(null);
  const queryClient = useQueryClient();

  const favorites = useStickerFavorites(open);
  const favoriteItems = favorites.data ?? [];

  const [recentReload, setRecentReload] = useState(0);
  const [recentState, setRecentState] = useState<RecentState>({
    accountId: null, status: 'loading', items: [],
  });
  const recent = recentState.accountId === accountId
    ? recentState
    : { accountId, status: 'loading' as const, items: [] };

  const { upload, start, retry, cancel } = useFileUpload();
  const [favoriteUpload, setFavoriteUpload] = useState<FavoriteUploadState | null>(null);
  const [refreshingFavorites, setRefreshingFavorites] = useState(false);
  const appliedUploadRef = useRef<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void loadRecentStickers(accountId).then(items => {
      if (!cancelled) setRecentState({ accountId, status: 'ready', items });
    }).catch(() => {
      if (!cancelled) setRecentState({ accountId, status: 'error', items: [] });
    });
    return () => { cancelled = true; };
  }, [accountId, recentReload]);

  useEffect(() => {
    if (upload.phase !== 'ready' || upload.target !== 'sticker' || !upload.file || !upload.uploadId) return;
    if (appliedUploadRef.current === upload.uploadId) return;
    appliedUploadRef.current = upload.uploadId;
    const uploadId = upload.uploadId;
    const fileId = upload.file.id;
    let cancelled = false;
    void chatSession.addStickerFavorite(fileId).then(result => {
      if (cancelled) return;
      const current = queryClient.getQueryData<StickerFavoriteView[]>(chatKeys.stickerFavorites);
      const confirmed = !result.syncError &&
        Boolean(current?.some(item => item.file_id === fileId));
      setFavoriteUpload({
        uploadId,
        fileId,
        status: confirmed ? 'confirmed' : 'sync_pending',
        message: confirmed
          ? '已添加到我的表情。'
          : '收藏请求已提交，但同步尚未确认。请刷新收藏。',
      });
      cancel();
    }).catch(caught => {
      if (cancelled) return;
      setFavoriteUpload({
        uploadId,
        fileId,
        status: 'failed',
        message: errorText(caught),
      });
      cancel();
    });
    return () => { cancelled = true; };
  }, [cancel, queryClient, upload.file, upload.phase, upload.target, upload.uploadId]);

  function rememberRecent(entry: RecentStickerEntry) {
    void recordRecentSticker(accountId, entry).then(items => {
      setRecentState({ accountId, status: 'ready', items });
    }).catch(() => {
      // Recents are local-only; a storage failure must not block sending.
    });
  }

  async function refreshFavorites() {
    if (favorites.isFetching || refreshingFavorites) return;
    setRefreshingFavorites(true);
    try {
      const result = await favorites.refetch();
      setFavoriteUpload(previous => {
        if (!previous) return previous;
        const confirmed = !result.error && Boolean(result.data?.some(item => item.file_id === previous.fileId));
        return {
          ...previous,
          status: confirmed ? 'confirmed' : 'sync_pending',
          message: confirmed ? '已添加到我的表情。' : '收藏同步尚未完成，请稍后刷新。',
        };
      });
    } catch {
      setFavoriteUpload(previous => previous
        ? { ...previous, status: 'sync_pending', message: '收藏同步尚未完成，请稍后刷新。' }
        : previous);
    } finally {
      setRefreshingFavorites(false);
    }
  }

  async function sendStickerFile(fileId: string, catalogTitle?: string) {
    if (sendingId) return;
    setSendingId(fileId);
    setSurfaceError('');
    try {
      await chatSession.sendMessage(roomId, canonicalFileContent(fileId), 'sticker');
      setOpen(false);
      rememberRecent(catalogTitle ? { kind: 'catalog', fileId, title: catalogTitle } : { kind: 'image', fileId });
    } catch (caught) {
      setSurfaceError(errorText(caught));
    } finally {
      setSendingId(null);
    }
  }

  function insertEmoji(value: string) {
    setOpen(false);
    setSurfaceError('');
    onInsertEmoji(value);
    rememberRecent({ kind: 'unicode', value });
  }

  function openRemove(fileId: string) {
    setRemoveError('');
    setOpen(false);
    setRemoveTarget(fileId);
  }

  function closeRemove(openValue: boolean) {
    if (removePending) return;
    setRemoveTarget(null);
    if (!openValue) {
      setTimeout(() => triggerRef.current?.focus(), 0);
    }
  }

  async function confirmRemove() {
    if (!removeTarget || removePending) return;
    setRemovePending(true);
    setRemoveError('');
    try {
      const result = await chatSession.removeStickerFavorite(removeTarget);
      const current = queryClient.getQueryData<StickerFavoriteView[]>(chatKeys.stickerFavorites);
      if (result.syncError || !current || current.some(item => item.file_id === removeTarget)) {
        setRemoveError('移除请求已提交，但同步尚未确认。请稍后重试刷新。');
        return;
      }
      setRemoveTarget(null);
      setTimeout(() => triggerRef.current?.focus(), 0);
    } catch (caught) {
      setRemoveError(errorText(caught));
    } finally {
      setRemovePending(false);
    }
  }

  function startAdd() {
    if (disabled || upload.phase !== 'idle' || favoriteUpload?.status === 'sync_pending') return;
    setSurfaceError('');
    setFavoriteUpload(null);
    appliedUploadRef.current = null;
    void start('sticker');
  }

  function retryRecent() {
    setRecentState({ accountId, status: 'loading', items: [] });
    setRecentReload(value => value + 1);
  }

  const uploadPercent = upload.total > 0
    ? Math.min(100, Math.round((upload.sent / upload.total) * 100))
    : 0;
  const uploadActive = upload.phase === 'picking' || upload.phase === 'uploading' ||
    upload.phase === 'processing';
  const favoriteInFlight = upload.phase === 'ready' && Boolean(upload.file) &&
    favoriteUpload?.uploadId !== upload.uploadId &&
    upload.phase === 'ready';
  const addDisabled = disabled || upload.phase !== 'idle' || favoriteUpload?.status === 'sync_pending' ||
    refreshingFavorites;
  const rawEmojiEntries = query.trim()
    ? searchEmoji(query)
    : category === 'all'
      ? searchEmoji('')
      : (EMOJI_CATEGORIES.find(item => item.id === category)?.entries ?? []);
  const emojiEntries = [...new Map(rawEmojiEntries.map(entry => [entry.value, entry])).values()];

  return (
    <>
      <Popover open={open} onOpenChange={value => {
        if (disabled && value) return;
        setOpen(value);
        if (value) {
          setRecentState({ accountId, status: 'loading', items: [] });
          setRecentReload(current => current + 1);
        }
      }}>
        <PopoverTrigger asChild>
          <Button
            ref={triggerRef}
            type="button"
            variant="ghost"
            size="icon"
            className="col-start-1 row-start-1 text-muted-foreground [&_svg]:size-6"
            aria-label="表情"
            disabled={disabled}
          >
            <Smile aria-hidden="true" />
          </Button>
        </PopoverTrigger>
        <PopoverContent
          side="top"
          align="start"
          sideOffset={6}
          className="w-[min(22rem,calc(100vw-2rem))] p-0"
          aria-label="表情面板"
        >
          <div className="flex max-h-[min(34rem,78vh)] min-h-0 flex-col overflow-y-auto">
            <div role="tablist" aria-label="表情面板标签" className="flex gap-1 border-b p-2">
              {PICKER_TABS.map(([key, label], index) => (
                <Button
                  key={key}
                  type="button"
                  role="tab"
                  tabIndex={tab === key ? 0 : -1}
                  aria-selected={tab === key}
                  aria-controls={`sticker-tab-${key}`}
                  id={`sticker-tab-button-${key}`}
                  variant={tab === key ? 'secondary' : 'ghost'}
                  size="sm"
                  className="h-11 flex-1 text-xs"
                  onClick={() => setTab(key)}
                  onKeyDown={event => {
                    const length = PICKER_TABS.length;
                    const to = event.key === 'Home' ? 0 : event.key === 'End' ? length - 1
                      : event.key === 'ArrowRight' ? (index + 1) % length
                        : event.key === 'ArrowLeft' ? (index + length - 1) % length : null;
                    if (to === null) return;
                    event.preventDefault();
                    setTab(PICKER_TABS[to][0]);
                    event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[to]?.focus();
                  }}
                >
                  {label}
                </Button>
              ))}
            </div>
            {surfaceError && (
              <div className="px-2 pt-2">
                <Alert variant="destructive" role="alert">
                  <AlertTitle>无法发送表情</AlertTitle>
                  <AlertDescription>{surfaceError}</AlertDescription>
                </Alert>
              </div>
            )}
            {(uploadActive || upload.phase === 'ready' || upload.phase === 'failed' || favoriteUpload) && (
              <div className="flex flex-col gap-2 border-b p-2">
                {upload.phase === 'picking' && (
                  <span className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                    <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    正在选择图片…
                  </span>
                )}
                {(upload.phase === 'uploading' || upload.phase === 'processing') && (
                  <div className="flex flex-col gap-1">
                    <Progress value={upload.phase === 'processing' ? 100 : uploadPercent} aria-label="上传进度" />
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-xs text-muted-foreground" role="status">
                        {upload.phase === 'processing'
                          ? '处理中…'
                          : `上传中 ${uploadPercent}% · ${upload.sent} / ${upload.total} 字节`}
                      </span>
                      <Button type="button" variant="outline" className="h-11" onClick={cancel}>取消上传</Button>
                    </div>
                  </div>
                )}
                {upload.phase === 'ready' && favoriteInFlight && (
                  <span className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                    <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    正在添加到我的表情…
                  </span>
                )}
                {upload.phase === 'failed' && upload.error && (
                  <Alert variant="destructive" role="alert">
                    <AlertTitle>表情上传失败</AlertTitle>
                    <AlertDescription className="flex flex-wrap items-center gap-2">
                      {upload.error.message}
                      {upload.retryable ? (
                        <Button type="button" variant="outline" className="h-11" onClick={() => void retry()}>
                          重试
                        </Button>
                      ) : (
                        <Button
                          type="button"
                          variant="outline"
                          className="h-11"
                          onClick={() => { cancel(); setFavoriteUpload(null); appliedUploadRef.current = null; setOpen(true); void start('sticker'); }}
                        >
                          重新选择
                        </Button>
                      )}
                      <Button
                        type="button"
                        variant="ghost"
                        className="h-11"
                        onClick={() => { cancel(); setFavoriteUpload(null); appliedUploadRef.current = null; }}
                      >
                        移除
                      </Button>
                    </AlertDescription>
                  </Alert>
                )}
                {favoriteUpload?.status === 'failed' && (
                  <Alert variant="destructive" role="alert">
                    <AlertTitle>无法添加到我的表情</AlertTitle>
                    <AlertDescription className="flex flex-wrap items-center gap-2">
                      {favoriteUpload.message}
                      <Button
                        type="button"
                        variant="outline"
                        className="h-11"
                        onClick={() => { cancel(); startAdd(); }}
                      >
                        重新选择
                      </Button>
                    </AlertDescription>
                  </Alert>
                )}
                {favoriteUpload?.status === 'sync_pending' && (
                  <Alert role="alert">
                    <AlertTitle>正在等待同步确认</AlertTitle>
                    <AlertDescription className="flex flex-wrap items-center gap-2">
                      {favoriteUpload.message}
                      <Button
                        type="button"
                        variant="outline"
                        className="h-11"
                        disabled={refreshingFavorites || favorites.isFetching}
                        aria-busy={refreshingFavorites || favorites.isFetching}
                        onClick={() => void refreshFavorites()}
                      >
                        {refreshingFavorites || favorites.isFetching ? '正在刷新…' : '刷新收藏'}
                      </Button>
                    </AlertDescription>
                  </Alert>
                )}
                {favoriteUpload?.status === 'confirmed' && (
                  <p className="text-sm text-muted-foreground" role="status">{favoriteUpload.message}</p>
                )}
              </div>
            )}
            {tab === 'mine' && (
              <div
                id="sticker-tab-mine"
                role="tabpanel"
                aria-labelledby="sticker-tab-button-mine"
                className="min-h-0 flex-1"
              >
                {favorites.isPending && !favorites.data ? (
                  <div className="flex h-64 items-center justify-center gap-2 text-sm text-muted-foreground" role="status">
                    <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    正在加载我的表情…
                  </div>
                ) : favorites.isError && !favorites.data ? (
                  <div className="flex h-64 flex-col items-center justify-center gap-2 p-2 text-center">
                    <Alert variant="destructive" role="alert" className="w-full">
                      <AlertTitle>无法加载我的表情</AlertTitle>
                      <AlertDescription className="flex flex-col items-start gap-2">
                        收藏尚未完成同步。
                        <Button
                          type="button"
                          variant="outline"
                          className="h-11"
                          disabled={favorites.isFetching}
                          onClick={() => void favorites.refetch()}
                        >
                          重试
                        </Button>
                      </AlertDescription>
                    </Alert>
                  </div>
                ) : favorites.isError && favoriteItems.length === 0 ? (
                  <div className="p-2">
                    <Alert variant="destructive" role="alert">
                      <AlertTitle>无法加载我的表情</AlertTitle>
                      <AlertDescription className="flex flex-wrap items-center gap-2">
                        收藏同步失败，暂未显示可靠的空状态。
                        <Button type="button" variant="outline" className="h-11" onClick={() => void favorites.refetch()}>
                          重试
                        </Button>
                      </AlertDescription>
                    </Alert>
                  </div>
                ) : favoriteItems.length === 0 ? (
                  <div className="flex h-64 flex-col items-center justify-center gap-2 text-sm text-muted-foreground">
                    <Smile aria-hidden="true" className="size-6" />
                    <span>还没有收藏表情。</span>
                  </div>
                ) : (
                  <div className="h-64 overflow-y-auto">
                    <div className="flex flex-col gap-2 p-2">
                      {favorites.isError && (
                        <Alert role="alert">
                          <AlertTitle>收藏同步失败</AlertTitle>
                          <AlertDescription className="flex flex-wrap items-center gap-2">
                            显示的是上次完整同步的收藏。
                            <Button type="button" variant="outline" className="h-11" onClick={() => void favorites.refetch()}>
                              重新加载
                            </Button>
                          </AlertDescription>
                        </Alert>
                      )}
                      <div className="grid grid-cols-3 gap-2">
                        {favoriteItems.map((item, index) => (
                          <StickerImageTile
                            key={item.file_id}
                            fileId={item.file_id}
                            label={`收藏表情 ${index + 1}`}
                            sendLabel="发送收藏表情"
                            removeLabel={`移除收藏表情 ${index + 1}`}
                            allowSendWhenUnavailable={false}
                            sending={sendingId === item.file_id}
                            onSend={() => void sendStickerFile(item.file_id)}
                            onRemove={() => openRemove(item.file_id)}
                          />
                        ))}
                      </div>
                    </div>
                  </div>
                )}
              </div>
            )}
            {open && tab === 'catalog' && (
              <StickerCatalogPanel
                accountId={accountId}
                favoriteIds={new Set(favoriteItems.map(item => item.file_id))}
                sendingId={sendingId}
                disabled={disabled}
                onSend={(fileId, title) => void sendStickerFile(fileId, title)}
              />
            )}
            {tab === 'recent' && (
              <div
                id="sticker-tab-recent"
                role="tabpanel"
                aria-labelledby="sticker-tab-button-recent"
                className="min-h-0 flex-1"
              >
                {recent.status === 'loading' ? (
                  <div className="flex h-64 items-center justify-center gap-2 text-sm text-muted-foreground" role="status">
                    <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    正在读取最近使用…
                  </div>
                ) : recent.status === 'error' ? (
                  <div className="p-2">
                    <Alert variant="destructive" role="alert">
                      <AlertTitle>无法读取最近使用</AlertTitle>
                      <AlertDescription className="flex flex-wrap items-center gap-2">
                        本机最近使用记录暂不可用。
                        <Button type="button" variant="outline" className="h-11" onClick={retryRecent}>重试</Button>
                      </AlertDescription>
                    </Alert>
                  </div>
                ) : recent.items.length === 0 ? (
                  <div className="flex h-64 items-center justify-center text-sm text-muted-foreground">
                    还没有最近使用的表情。
                  </div>
                ) : (
                  <div className="h-64 overflow-y-auto">
                    <div className="grid grid-cols-3 gap-2 p-2">
                      {recent.items.map((entry, index) => entry.kind === 'unicode' ? (
                        <div key={`u:${entry.value}`} className="flex flex-col gap-1">
                          <Button
                            type="button"
                            variant="outline"
                            className="h-20 w-full text-2xl"
                            aria-label={`插入表情：${emojiName(entry.value)}`}
                            onClick={() => insertEmoji(entry.value)}
                          >
                            {entry.value}
                          </Button>
                          <div className="h-11" aria-hidden="true" />
                        </div>
                      ) : (
                        <StickerImageTile
                          key={`i:${entry.fileId}`}
                          fileId={entry.fileId}
                          label={entry.kind === 'catalog' ? entry.title : `最近表情 ${index + 1}`}
                          sendLabel="发送最近使用的表情"
                          removeLabel={`移除最近使用的表情 ${index + 1}`}
                          allowSendWhenUnavailable={entry.kind !== 'catalog'}
                          catalog={entry.kind === 'catalog'}
                          sending={sendingId === entry.fileId}
                          onSend={() => void sendStickerFile(entry.fileId, entry.kind === 'catalog' ? entry.title : undefined)}
                          onRemove={() => {
                            void removeRecentSticker(accountId, entry).then(items => {
                              setRecentState({ accountId, status: 'ready', items });
                            }).catch(() => {
                              setRecentState({ accountId, status: 'error', items: recent.items });
                            });
                          }}
                        />
                      ))}
                    </div>
                  </div>
                )}
              </div>
            )}
            {tab === 'emoji' && (
              <div
                id="sticker-tab-emoji"
                role="tabpanel"
                aria-labelledby="sticker-tab-button-emoji"
                className="min-h-0 flex-1"
              >
                <div className="flex flex-col gap-2 p-2 pb-0">
                  <Input
                    type="search"
                    aria-label="搜索表情"
                    placeholder="搜索表情"
                    className="h-11"
                    value={query}
                    onChange={event => setQuery(event.target.value)}
                  />
                  <div className="flex flex-wrap gap-1" aria-label="表情分类">
                    <Button
                      type="button"
                      aria-pressed={category === 'all'}
                      variant={category === 'all' ? 'secondary' : 'ghost'}
                      size="sm"
                      className="h-11 text-xs"
                      onClick={() => { setQuery(''); setCategory('all'); }}
                    >
                      全部
                    </Button>
                    {EMOJI_CATEGORIES.map(item => (
                      <Button
                        key={item.id}
                        type="button"
                        aria-pressed={category === item.id}
                        variant={category === item.id ? 'secondary' : 'ghost'}
                        size="sm"
                        className="h-11 text-xs"
                        onClick={() => { setQuery(''); setCategory(item.id); }}
                      >
                        {item.label}
                      </Button>
                    ))}
                  </div>
                </div>
                <div className="h-56 overflow-y-auto">
                  {emojiEntries.length === 0 ? (
                    <div className="flex h-56 items-center justify-center text-sm text-muted-foreground">
                      没有找到匹配的表情。
                    </div>
                  ) : (
                    <div className="grid grid-cols-6 gap-1 p-2">
                      {emojiEntries.map(entry => (
                        <Button
                          key={entry.value}
                          type="button"
                          variant="ghost"
                          className="h-11 min-w-11 text-xl"
                          aria-label={`插入表情：${entry.name}`}
                          title={entry.name}
                          onClick={() => insertEmoji(entry.value)}
                        >
                          {entry.value}
                        </Button>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}
            <div className="border-t p-2">
              <Button
                type="button"
                variant="outline"
                className="h-11 w-full justify-start"
                disabled={addDisabled}
                aria-busy={upload.phase === 'picking' || upload.phase === 'uploading' ||
                  upload.phase === 'processing' || favoriteInFlight}
                onClick={startAdd}
              >
                <Plus aria-hidden="true" />添加表情
              </Button>
            </div>
          </div>
        </PopoverContent>
      </Popover>
      <ConfirmDialog
        open={removeTarget !== null}
        onOpenChange={closeRemove}
        title="移除表情"
        description="移除后，该表情会从“我的表情”中消失；原文件和已发送消息不会被删除。"
        confirmLabel="移除"
        destructive
        pending={removePending}
        error={removeError}
        onConfirm={() => void confirmRemove()}
      />
    </>
  );
}
