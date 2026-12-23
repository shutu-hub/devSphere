import { useState, type FormEvent } from 'react';
import { LoaderCircle, UserPlus } from 'lucide-react';
import { sendContactRequest } from '../../shared/api/chat';
import type { ContactRequestOutcome, UserProfile } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { useChatStore } from '../chat/chat-store';
import { errorText } from '../chat/format';
import { useBlocks, useContacts } from '../chat/queries';
import { retryGuard, runRelationWrite } from './relation-actions';

const REQUEST_SEGMENTS = ['contacts', 'friend_requests'] as const;

function outcomeText(outcome: ContactRequestOutcome): string {
  if (outcome === 'pending') return '好友申请已发送。';
  if (outcome === 'accepted') return '对方已向你发送申请，你们已成为好友。';
  return '你们已经是好友。';
}

/**
 * Sends a real friend request for a resolved user id. The visible relation and
 * request collections only change after a complete /sync round confirms; the
 * server outcome is display feedback, never a local relation patch.
 */
export function AddFriendAction({
  targetId,
  profile,
  autoFocusMessage = false,
}: {
  targetId: string;
  profile: UserProfile | null;
  autoFocusMessage?: boolean;
}) {
  const contacts = useContacts();
  const blocks = useBlocks();
  const guards = useChatStore(state => state.guards);
  const [message, setMessage] = useState('');
  const [sending, setSending] = useState(false);
  const [outcome, setOutcome] = useState<ContactRequestOutcome | null>(null);
  const [error, setError] = useState('');
  const [confirmFailed, setConfirmFailed] = useState(false);

  const targetGuards = Object.values(guards).filter(guard => guard.targetId === targetId);
  const pendingGuard = targetGuards.some(guard => guard.state === 'pending');
  const failedGuards = targetGuards.filter(guard => guard.state === 'failed');
  const relationReady = contacts.isSuccess && blocks.isSuccess;
  const alreadyFriend = Boolean(contacts.data?.some(item => item.user_id === targetId));
  const blocked = Boolean(blocks.data?.some(item => item.user_id === targetId));
  const sendingGuard = targetGuards.some(guard => guard.key === `add-friend:${targetId}`);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (sending || outcome || sendingGuard || pendingGuard) return;
    if (!relationReady) {
      setError('正在确认联系人状态，请稍后重试。');
      return;
    }
    if (alreadyFriend || blocked) return;
    if (Array.from(message).length > 200) {
      setError('附言不能超过 200 个字符。');
      return;
    }
    setSending(true);
    setError('');
    setConfirmFailed(false);
    const result = await runRelationWrite({
      key: `add-friend:${targetId}`,
      targetId,
      segments: [...REQUEST_SEGMENTS],
      blocksSending: true,
      write: () => sendContactRequest(targetId, message.length > 0 ? message : undefined),
    });
    setSending(false);
    if (!result.ok) {
      setError(errorText(result.error, {
        friend_request_unavailable: '暂时无法发送好友申请。',
        user_not_found: '未找到该用户。',
      }));
      return;
    }
    setOutcome(result.result.outcome);
    setConfirmFailed(result.confirmError !== null);
  }

  async function retryFailedGuards() {
    for (const guard of failedGuards) {
      await retryGuard(guard.key, guard.segments);
    }
    setConfirmFailed(false);
  }

  if (contacts.isPending || blocks.isPending) {
    return (
      <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
        <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        正在确认联系人状态…
      </p>
    );
  }

  if (contacts.isError || blocks.isError) {
    return (
      <Alert variant="destructive" role="alert">
        <AlertTitle>无法确认联系人状态</AlertTitle>
        <AlertDescription className="flex flex-col items-start gap-2">
          无法确认当前好友关系，请稍后重试。
          <Button
            type="button"
            variant="outline"
            className="h-11"
            onClick={() => { void contacts.refetch(); void blocks.refetch(); }}
          >
            重试
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  return (
    <form className="flex flex-col gap-3" onSubmit={event => void submit(event)}>
      {blocked && (
        <Alert role="status">
          <AlertTitle>已加入黑名单</AlertTitle>
          <AlertDescription>你已将对方加入黑名单，无法发送好友申请。可先在黑名单中移出。</AlertDescription>
        </Alert>
      )}
      {alreadyFriend && !blocked && (
        <Alert role="status">
          <AlertTitle>已是好友</AlertTitle>
          <AlertDescription>你们已经是好友。</AlertDescription>
        </Alert>
      )}
      {outcome && (
        <Alert role="status">
          <AlertTitle>好友申请</AlertTitle>
          <AlertDescription>{outcomeText(outcome)}</AlertDescription>
        </Alert>
      )}
      {(confirmFailed || failedGuards.length > 0) && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>操作已提交，列表尚未更新。</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {failedGuards[0]?.message ?? '同步尚未完成，请重试刷新。'}
            <Button type="button" variant="outline" className="h-11" onClick={() => void retryFailedGuards()}>
              重试刷新
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {error && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>无法发送好友申请</AlertTitle>
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      {!blocked && !alreadyFriend && (
        <>
          <div className="flex flex-col gap-2">
            <Label htmlFor={`friend-message-${targetId}`}>附言（可选）</Label>
            <Input
              id={`friend-message-${targetId}`}
              className="h-11"
              maxLength={200}
              autoFocus={autoFocusMessage}
              disabled={sending || pendingGuard || outcome !== null}
              value={message}
              onChange={event => setMessage(event.target.value)}
              aria-describedby={`friend-message-hint-${targetId}`}
            />
            <p id={`friend-message-hint-${targetId}`} className="text-xs text-muted-foreground">
              最多 200 个字符。
            </p>
          </div>
          <Button
            type="submit"
            className="h-11 self-start"
            disabled={sending || pendingGuard || outcome !== null || !relationReady}
            aria-busy={sending}
          >
            {sending ? <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <UserPlus aria-hidden="true" />}
            {sending ? '发送中…' : '发送好友申请'}
          </Button>
        </>
      )}
      {profile && !blocked && !alreadyFriend && pendingGuard && !sending && (
        <p className="text-sm text-muted-foreground" role="status">正在更新…</p>
      )}
    </form>
  );
}
