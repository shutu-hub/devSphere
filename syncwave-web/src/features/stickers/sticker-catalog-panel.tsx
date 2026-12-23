import { useState } from 'react';
import { useInfiniteQuery } from '@tanstack/react-query';
import { ImageOff, LoaderCircle } from 'lucide-react';
import { desktop, type StickerPackItem } from '../../shared/api/desktop';
import { createClientMsgId } from '../../shared/lib/random-id';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Input } from '../../shared/ui/input';
import { errorText } from '../chat/format';
import { chatSession } from '../chat/session-runtime';
import { useFileImage } from '../files/use-file-image';

const ITEMS_PER_PAGE = 12;

async function fetchPacks(after: string | null, signal: AbortSignal) {
  signal.throwIfAborted();
  const operationId = createClientMsgId();
  const cancel = () => { void desktop().files.cancelOperation(operationId).catch(() => {}); };
  signal.addEventListener('abort', cancel, { once: true });
  try {
    const result = await desktop().files.listStickerPacks({ operationId, after });
    if (!result.ok) throw new Error(result.error.message);
    return result;
  } finally {
    signal.removeEventListener('abort', cancel);
  }
}

function PackItem({ item, sending, saving, favorite, disabled, onSend, onFavorite }: {
  item: StickerPackItem;
  sending: boolean;
  saving: boolean;
  favorite: boolean;
  disabled: boolean;
  onSend: () => void;
  onFavorite: () => void;
}) {
  const image = useFileImage({ fileId: item.file_id, context: { kind: 'sticker_pack' }, variant: 'thumbnail' });
  return (
    <div className="flex min-w-0 flex-col gap-1" data-sticker-file-id={item.file_id}>
      {image.status === 'error' ? (
        <Button type="button" variant="outline" className="h-20 flex-col" onClick={image.retry} aria-label={`重试预览：${item.title}`}>
          <ImageOff aria-hidden="true" />重试
        </Button>
      ) : (
        <Button
          type="button"
          variant="outline"
          className="h-20 w-full overflow-hidden p-2"
          disabled={disabled || sending || image.status !== 'ready'}
          aria-label={`发送套装表情：${item.title}`}
          onClick={onSend}
        >
          {image.status === 'ready' && !sending ? (
            <img src={image.url} alt="" draggable={false} className="size-full object-contain" />
          ) : <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
        </Button>
      )}
      <span className="truncate text-center text-xs" title={item.title}>{item.title}</span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        disabled={disabled || favorite || saving || image.status !== 'ready'}
        aria-label={`${favorite ? '已收藏' : '收藏'}：${item.title}`}
        onClick={onFavorite}
      >
        {favorite ? '已收藏' : saving ? '收藏中…' : '收藏'}
      </Button>
    </div>
  );
}

export function StickerCatalogPanel({ accountId, favoriteIds, sendingId, disabled, onSend }: {
  accountId: string;
  favoriteIds: ReadonlySet<string>;
  sendingId: string | null;
  disabled: boolean;
  onSend: (fileId: string, title: string) => void;
}) {
  const catalog = useInfiniteQuery({
    queryKey: ['sticker-packs', accountId],
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) => fetchPacks(pageParam, signal),
    getNextPageParam: page => page.nextAfter,
    retry: false,
  });
  const [selected, setSelected] = useState<string | null>(null);
  const [search, setSearch] = useState('');
  const [page, setPage] = useState(0);
  const [savingId, setSavingId] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);

  const packs = catalog.data?.pages.flatMap(item => item.packs) ?? [];
  const pack = packs.find(item => item.id === selected) ?? packs[0];
  const keyword = search.trim().toLocaleLowerCase();
  const matches = pack?.items.filter(item => [item.title, ...item.keywords]
    .some(label => label.toLocaleLowerCase().includes(keyword))) ?? [];
  const lastPage = Math.max(0, Math.ceil(matches.length / ITEMS_PER_PAGE) - 1);
  const currentPage = Math.min(page, lastPage);
  const visible = matches.slice(currentPage * ITEMS_PER_PAGE, (currentPage + 1) * ITEMS_PER_PAGE);

  async function addFavorite(item: StickerPackItem) {
    if (savingId || disabled) return;
    setSavingId(item.file_id);
    setNotice(null);
    try {
      const result = await chatSession.addStickerFavorite(item.file_id);
      setNotice(result.syncError
        ? { text: '收藏已提交，正在等待同步。', error: false }
        : { text: `已收藏 ${item.title}。`, error: false });
    } catch (error) {
      setNotice({ text: errorText(error), error: true });
    } finally {
      setSavingId(null);
    }
  }

  return (
    <div id="sticker-tab-catalog" role="tabpanel" aria-labelledby="sticker-tab-button-catalog" className="flex flex-col gap-2 p-2">
      {catalog.isPending && <p role="status" className="p-2 text-sm text-muted-foreground">正在加载表情套装…</p>}
      {catalog.isError && (
        <Alert variant="destructive">
          <AlertTitle>无法加载表情套装</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {catalog.error.message}
            <Button type="button" variant="outline" disabled={catalog.isFetching} onClick={() => void catalog.refetch()}>重试</Button>
          </AlertDescription>
        </Alert>
      )}
      {catalog.isSuccess && !pack && <p className="p-2 text-sm text-muted-foreground">暂无表情套装。</p>}
      {pack && (
        <>
          <div className="flex flex-wrap gap-1" aria-label="表情套装">
            {packs.map(item => (
              <Button
                key={item.id}
                type="button"
                size="sm"
                variant={item.id === pack.id ? 'secondary' : 'ghost'}
                aria-pressed={item.id === pack.id}
                onClick={() => { setSelected(item.id); setPage(0); }}
              >
                {item.title}
              </Button>
            ))}
            {catalog.hasNextPage && (
              <Button type="button" size="sm" variant="ghost" disabled={catalog.isFetching} onClick={() => void catalog.fetchNextPage()}>
                {catalog.isFetchingNextPage ? '加载中…' : '更多套装'}
              </Button>
            )}
          </div>
          <Input
            type="search"
            aria-label="搜索套装表情"
            placeholder="搜索套装表情"
            value={search}
            onChange={event => { setSearch(event.target.value); setPage(0); }}
          />
          {notice && <p role={notice.error ? 'alert' : 'status'} className="text-sm text-muted-foreground">{notice.text}</p>}
          {visible.length === 0 ? (
            <p className="p-2 text-sm text-muted-foreground">没有匹配的表情。</p>
          ) : (
            <div className="grid grid-cols-3 gap-2">
              {visible.map(item => (
                <PackItem
                  key={item.file_id}
                  item={item}
                  sending={sendingId === item.file_id}
                  saving={savingId === item.file_id}
                  favorite={favoriteIds.has(item.file_id)}
                  disabled={disabled || sendingId !== null}
                  onSend={() => onSend(item.file_id, item.title)}
                  onFavorite={() => void addFavorite(item)}
                />
              ))}
            </div>
          )}
          {lastPage > 0 && (
            <div className="flex justify-between gap-2">
              <Button type="button" variant="outline" disabled={currentPage === 0} onClick={() => setPage(currentPage - 1)}>上一页</Button>
              <Button type="button" variant="outline" disabled={currentPage === lastPage} onClick={() => setPage(currentPage + 1)}>下一页</Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
