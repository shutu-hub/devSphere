import { useState } from 'react';
import { ArrowLeft, LoaderCircle, UserCheck, UserX, X } from 'lucide-react';
import {
  acceptContactRequest,
  cancelContactRequest,
  rejectContactRequest,
} from '../../shared/api/chat';
import type { SyncFriendRequestView } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Badge } from '../../shared/ui/badge';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { useChatStore } from '../chat/chat-store';
import { dateText, errorText } from '../chat/format';
import { useFriendRequests, useProfile } from '../chat/queries';
import { UserAvatar } from '@/shared/components/user-avatar';
import { contactName, sortedRequests } from './model';
import { retryGuard, runRelationWrite } from './relation-actions';

type RequestAction = 'accept' | 'reject' | 'cancel';

function RequestRow({
  request,
  selfId,
  busy,
  onAction,
}: {
  request: SyncFriendRequestView;
  selfId: string;
  busy: boolean;
  onAction: (request: SyncFriendRequestView, action: RequestAction) => void;
}) {
  const incoming = request.target_id === selfId;
  const peerId = incoming ? request.requester_id : request.target_id;
  const profile = useProfile(peerId);
  const guard = useChatStore(state => state.guards[`request:${request.id}`]);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = contactName(profile.data, null, state);
  const pending = busy || guard?.state === 'pending';
  const failed = guard?.state === 'failed';
  const disabled = pending || failed;

  async function retry() {
    if (guard) await retryGuard(guard.key, guard.segments);
  }

  return (
    <div className="flex flex-col gap-2 rounded-lg border p-3" data-request-id={request.id}>
      <div className="flex items-start gap-3">
        <UserAvatar profile={profile.data ?? null} />
        <div className="min-w-0 flex-1">
          <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
            <span className="min-w-0 break-words">{name}</span>
            <Badge variant="outline">{incoming ? '收到申请' : '已发送'}</Badge>
          </p>
          <p className="text-xs text-muted-foreground">
            {profile.data ? `@${profile.data.username}` : state === 'error' ? '资料暂不可用' : '加载中…'}
            {' · '}
            {dateText(request.created_at)}
          </p>
          {request.message && (
            <p className="mt-2 text-sm break-words whitespace-pre-wrap">{request.message}</p>
          )}
        </div>
      </div>
      {pending && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在更新…
        </p>
      )}
      {failed && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>操作已提交，列表尚未更新。</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {guard?.message ?? '同步尚未完成，请重试刷新。'}
            <Button type="button" variant="outline" className="h-11" onClick={() => void retry()}>
              重试刷新
            </Button>
          </AlertDescription>
        </Alert>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        {incoming ? (
          <>
            <Button
              type="button"
              variant="outline"
              className="h-11"
              disabled={disabled}
              onClick={() => onAction(request, 'reject')}
            >
              <UserX aria-hidden="true" />拒绝
            </Button>
            <Button
              type="button"
              className="h-11"
              disabled={disabled}
              onClick={() => onAction(request, 'accept')}
            >
              <UserCheck aria-hidden="true" />接受
            </Button>
          </>
        ) : (
          <Button
            type="button"
            variant="outline"
            className="h-11"
            disabled={disabled}
            onClick={() => onAction(request, 'cancel')}
          >
            <X aria-hidden="true" />取消申请
          </Button>
        )}
      </div>
    </div>
  );
}

export function NewFriendsPanel({
  selfId,
  onBack,
}: {
  selfId: string;
  onBack?: () => void;
}) {
  const requests = useFriendRequests();
  const [busyId, setBusyId] = useState('');
  const [actionError, setActionError] = useState('');

  async function act(request: SyncFriendRequestView, action: RequestAction) {
    if (busyId) return;
    setBusyId(request.id);
    setActionError('');
    const incoming = request.target_id === selfId;
    const peerId = incoming ? request.requester_id : request.target_id;
    const segments = action === 'accept'
      ? ['contacts', 'friend_requests'] as const
      : ['friend_requests'] as const;
    const write = action === 'accept'
      ? () => acceptContactRequest(request.id)
      : action === 'reject'
        ? () => rejectContactRequest(request.id)
        : () => cancelContactRequest(request.id);
    const result = await runRelationWrite({
      key: `request:${request.id}`,
      targetId: peerId,
      segments: [...segments],
      blocksSending: action === 'accept',
      write,
    });
    setBusyId('');
    if (!result.ok) {
      setActionError(errorText(result.error, {
        contact_request_conflict: '该申请已处理或不存在。',
        contact_request_not_found: '该申请已处理或不存在。',
        forbidden: '没有权限处理该申请。',
      }));
    }
  }

  const ordered = sortedRequests(requests.data ?? []);
  const incoming = ordered.filter(item => item.target_id === selfId);
  const outgoing = ordered.filter(item => item.requester_id === selfId);

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-2 border-b px-3 py-2">
        {onBack && (
          <Button type="button" variant="ghost" size="icon" className="h-11 w-11 sm:hidden" aria-label="返回通讯录" onClick={onBack}>
            <ArrowLeft aria-hidden="true" />
          </Button>
        )}
        <h2 className="min-w-0 flex-1 truncate text-base font-semibold">新的朋友</h2>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
        {actionError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法处理好友申请</AlertTitle>
            <AlertDescription>{actionError}</AlertDescription>
          </Alert>
        )}
        {requests.isPending && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载好友申请…
          </p>
        )}
        {requests.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法加载好友申请</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {errorText(requests.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void requests.refetch()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
        {requests.isSuccess && ordered.length === 0 && (
          <Empty className="flex-1">
            <EmptyHeader>
              <EmptyMedia variant="icon"><UserCheck aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>暂无新的朋友</EmptyTitle>
            </EmptyHeader>
          </Empty>
        )}
        {ordered.length > 0 && (
          <>
            {incoming.length > 0 && (
              <section className="flex flex-col gap-2" aria-label="收到的申请">
                <h3 className="text-sm font-medium text-muted-foreground">收到的申请</h3>
                {incoming.map(request => (
                  <RequestRow
                    key={request.id}
                    request={request}
                    selfId={selfId}
                    busy={busyId === request.id}
                    onAction={(item, action) => void act(item, action)}
                  />
                ))}
              </section>
            )}
            {outgoing.length > 0 && (
              <section className="flex flex-col gap-2" aria-label="发出的申请">
                <h3 className="text-sm font-medium text-muted-foreground">发出的申请</h3>
                {outgoing.map(request => (
                  <RequestRow
                    key={request.id}
                    request={request}
                    selfId={selfId}
                    busy={busyId === request.id}
                    onAction={(item, action) => void act(item, action)}
                  />
                ))}
              </section>
            )}
          </>
        )}
      </div>
    </div>
  );
}
