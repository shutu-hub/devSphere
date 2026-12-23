import { useState } from 'react';
import { Button } from '../../shared/ui/button';
import { ChatApiError } from '../../shared/api/chat';
import { useStickerFavorites } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import { errorText } from '../chat/format';

type AddPhase = 'idle' | 'adding' | 'error';

export function StickerFavoriteAction({
  fileId,
  messageId,
}: {
  fileId: string;
  messageId: string;
}) {
  const favorites = useStickerFavorites(true);
  const [phase, setPhase] = useState<AddPhase>('idle');
  const [error, setError] = useState('');
  const [needsSyncRefresh, setNeedsSyncRefresh] = useState(false);
  const alreadyFavorite = Boolean(favorites.data?.some(item => item.file_id === fileId));

  async function add() {
    if (phase === 'adding') return;
    setPhase('adding');
    setError('');
    setNeedsSyncRefresh(false);
    try {
      const result = await chatSession.addStickerFavorite(fileId, messageId);
      if (result.syncError) {
        setPhase('error');
        setNeedsSyncRefresh(true);
        setError('收藏请求已提交，但同步尚未确认。请刷新收藏。');
      } else {
        setPhase('idle');
      }
    } catch (caught) {
      setPhase('error');
      setNeedsSyncRefresh(caught instanceof ChatApiError && caught.code === 'sticker_favorite_version_conflict');
      setError(errorText(caught));
    }
  }

  async function refresh() {
    if (favorites.isFetching) return;
    setPhase('adding');
    setError('');
    try {
      await favorites.refetch();
      setPhase('idle');
      setNeedsSyncRefresh(false);
    } catch {
      setPhase('error');
      setNeedsSyncRefresh(true);
      setError('收藏同步尚未完成，请稍后刷新。');
    }
  }

  if (alreadyFavorite) {
    return <span role="status" className="text-xs text-muted-foreground">已收藏</span>;
  }

  return (
    <span className="flex flex-wrap items-center gap-2">
      {needsSyncRefresh ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="h-11 min-w-11"
          disabled={phase === 'adding' || favorites.isFetching}
          aria-busy={phase === 'adding' || favorites.isFetching}
          onClick={() => void refresh()}
        >
          {phase === 'adding' || favorites.isFetching ? '正在刷新…' : '刷新收藏'}
        </Button>
      ) : (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="h-11 min-w-11 px-0"
          disabled={phase === 'adding'}
          aria-busy={phase === 'adding'}
          onClick={() => void add()}
        >
          {phase === 'adding' ? '正在添加…' : '添加到我的表情'}
        </Button>
      )}
      {error && <span role="alert" className="text-xs text-destructive">{error}</span>}
    </span>
  );
}
