import { useState } from 'react';
import { ArrowLeft, LoaderCircle, ShieldOff } from 'lucide-react';
import { unblockContact } from '../../shared/api/chat';
import type { UserBlockView } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { useChatStore } from '../chat/chat-store';
import { dateText, errorText } from '../chat/format';
import { useBlocks, useProfile } from '../chat/queries';
import { UserAvatar } from '@/shared/components/user-avatar';
import { contactName, sortedBlocks } from './model';
import { retryGuard, runRelationWrite } from './relation-actions';

function BlockRow({ block, busy, onUnblock }: {
  block: UserBlockView;
  busy: boolean;
  onUnblock: (block: UserBlockView) => void;
}) {
  const profile = useProfile(block.user_id);
  const guard = useChatStore(state => state.guards[`block:${block.user_id}`]);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = contactName(profile.data, null, state);
  const pending = busy || guard?.state === 'pending';
  const failed = guard?.state === 'failed';
  return (
    <div className="flex flex-col gap-2 rounded-lg border p-3" data-block-id={block.user_id}>
      <div className="flex items-start gap-3">
        <UserAvatar profile={profile.data ?? null} />
        <div className="min-w-0 flex-1">
          <p className="break-words text-sm font-medium">{name}</p>
          <p className="text-xs text-muted-foreground">
            {profile.data ? `@${profile.data.username}` : state === 'error' ? '资料暂不可用' : '加载中…'}
            {' · '}
            {dateText(block.created_at)}
          </p>
        </div>
        <Button
          type="button"
          variant="outline"
          className="h-11 shrink-0"
          disabled={pending || failed}
          onClick={() => onUnblock(block)}
        >
          {pending ? '正在更新…' : '移出黑名单'}
        </Button>
      </div>
      {pending && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在更新…
        </p>
      )}
      {failed && guard && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>操作已提交，列表尚未更新。</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {guard.message ?? '同步尚未完成，请重试刷新。'}
            <Button type="button" variant="outline" className="h-11" onClick={() => void retryGuard(guard.key, guard.segments)}>
              重试刷新
            </Button>
          </AlertDescription>
        </Alert>
      )}
    </div>
  );
}

export function BlocksPanel({ onBack }: { onBack?: () => void }) {
  const blocks = useBlocks();
  const [busyId, setBusyId] = useState('');
  const [actionError, setActionError] = useState('');
  const ordered = sortedBlocks(blocks.data ?? []);

  async function unblock(block: UserBlockView) {
    if (busyId) return;
    setBusyId(block.user_id);
    setActionError('');
    const result = await runRelationWrite({
      key: `block:${block.user_id}`,
      targetId: block.user_id,
      segments: ['blocks'],
      blocksSending: false,
      write: () => unblockContact(block.user_id),
    });
    setBusyId('');
    if (!result.ok) setActionError(errorText(result.error));
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-2 border-b px-3 py-2">
        {onBack && (
          <Button type="button" variant="ghost" size="icon" className="h-11 w-11 sm:hidden" aria-label="返回通讯录" onClick={onBack}>
            <ArrowLeft aria-hidden="true" />
          </Button>
        )}
        <h2 className="min-w-0 flex-1 truncate text-base font-semibold">黑名单</h2>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
        <p className="text-sm text-muted-foreground">移出黑名单不会恢复好友关系或旧备注。</p>
        {actionError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法移出黑名单</AlertTitle>
            <AlertDescription>{actionError}</AlertDescription>
          </Alert>
        )}
        {blocks.isPending && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载黑名单…
          </p>
        )}
        {blocks.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法加载黑名单</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {errorText(blocks.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void blocks.refetch()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
        {blocks.isSuccess && ordered.length === 0 && (
          <Empty className="flex-1">
            <EmptyHeader>
              <EmptyMedia variant="icon"><ShieldOff aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>黑名单为空</EmptyTitle>
            </EmptyHeader>
            <EmptyContent>
              <p className="text-sm text-muted-foreground">你还没有把任何用户加入黑名单。</p>
            </EmptyContent>
          </Empty>
        )}
        {ordered.length > 0 && (
          <div className="flex flex-col gap-2">
            {ordered.map(block => (
              <BlockRow
                key={block.user_id}
                block={block}
                busy={busyId === block.user_id}
                onUnblock={item => void unblock(item)}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
