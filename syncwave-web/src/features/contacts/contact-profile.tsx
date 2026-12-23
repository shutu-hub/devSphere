import { useRef, useState } from 'react';
import { ArrowLeft, Ellipsis, LoaderCircle, MessageCircle, Pencil, Shield, ShieldOff, UserMinus, UserPlus } from 'lucide-react';
import {
  ChatApiError,
  blockContact,
  removeContact,
  setContactRemark,
  unblockContact,
} from '../../shared/api/chat';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '../../shared/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '../../shared/ui/dropdown-menu';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { cn } from '../../shared/lib/utils';
import { useChatStore } from '../chat/chat-store';
import { errorText } from '../chat/format';
import { useBlocks, useContacts, useFriendRequests, useProfile } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import { AddFriendDialog } from './add-friend-dialog';
import { relationInfo } from './model';
import { ProfileCard } from './profile-card';
import { refreshSegments, retryGuard, runRelationWrite } from './relation-actions';
import { MomentsPrivacyDialog } from '../moments/moments-privacy';
import { PresenceLine } from '../presence/presence-line';
import { usePresenceTargets } from '../presence/presence-runtime';

export function ContactProfilePanel({
  userId,
  selfId,
  title = '联系人资料',
  onBack,
  backLabel = '返回通讯录',
  backMode = 'narrow',
  headerClassName,
}: {
  userId: string;
  selfId: string;
  title?: string;
  onBack?: () => void;
  backLabel?: string;
  backMode?: 'narrow' | 'always';
  headerClassName?: string;
}) {
  const profile = useProfile(userId);
  const contacts = useContacts();
  const requests = useFriendRequests();
  const blocks = useBlocks();
  const guards = useChatStore(state => state.guards);
  const [profileAction, setProfileAction] = useState<'remark' | 'privacy' | 'remove' | 'block' | null>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);
  const [confirmError, setConfirmError] = useState('');
  const [remarkValue, setRemarkValue] = useState('');
  const [remarkBusy, setRemarkBusy] = useState(false);
  const [remarkError, setRemarkError] = useState('');
  const [addFriendOpen, setAddFriendOpen] = useState(false);
  const [messagePending, setMessagePending] = useState(false);
  const [actionError, setActionError] = useState('');
  const headingRef = useRef<HTMLHeadingElement>(null);
  const moreActionsRef = useRef<HTMLButtonElement>(null);

  const profileState = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const relationPending = contacts.isPending || requests.isPending || blocks.isPending;
  const relationError = contacts.isError || requests.isError || blocks.isError;
  const relation = relationInfo(selfId, userId, contacts.data, requests.data, blocks.data);
  const targetGuards = Object.values(guards).filter(guard => guard.targetId === userId);
  const pendingGuard = targetGuards.some(guard => guard.state === 'pending');
  const failedGuards = targetGuards.filter(guard => guard.state === 'failed');
  const relationDisabled = pendingGuard || failedGuards.length > 0;
  const self = userId === selfId;
  const showFriendActions = !self && !relationPending && !relationError && relation?.kind === 'friend';
  usePresenceTargets(self ? [] : [userId]);

  function restoreActionFocus(event: Event) {
    event.preventDefault();
    const trigger = moreActionsRef.current;
    if (trigger && !trigger.disabled) trigger.focus();
    else headingRef.current?.focus();
  }

  async function retryRelation() {
    await Promise.all([contacts.refetch(), requests.refetch(), blocks.refetch()]);
  }

  async function retryFailedGuards() {
    for (const guard of failedGuards) await retryGuard(guard.key, guard.segments);
  }

  async function openDirect() {
    if (messagePending) return;
    setMessagePending(true);
    setActionError('');
    try {
      const room = await chatSession.createRoom({ type: 'direct', member_ids: [userId] });
      useChatStore.getState().setSelectedRoom(room.id);
      useChatStore.getState().setWorkspace('messages');
    } catch (error) {
      setActionError(errorText(error, { friendship_required: '你们当前不是好友，无法发送消息。' }));
      if (error instanceof ChatApiError && (error.status === 403 || error.status === 409)) {
        void refreshSegments(['contacts', 'blocks', 'friend_requests', 'rooms']).catch(() => {});
      }
    } finally {
      setMessagePending(false);
    }
  }

  async function confirmRemove() {
    setConfirmBusy(true);
    setConfirmError('');
    const result = await runRelationWrite({
      key: `contact-remove:${userId}`,
      targetId: userId,
      segments: ['contacts'],
      blocksSending: true,
      write: () => removeContact(userId),
    });
    setConfirmBusy(false);
    if (!result.ok) {
      setConfirmError(errorText(result.error, {
        friendship_required: '你们当前不是好友。',
      }));
      return;
    }
    setProfileAction(null);
  }

  async function confirmBlock() {
    setConfirmBusy(true);
    setConfirmError('');
    const result = await runRelationWrite({
      key: `contact-block:${userId}`,
      targetId: userId,
      segments: ['contacts', 'friend_requests', 'blocks'],
      blocksSending: true,
      write: () => blockContact(userId),
    });
    setConfirmBusy(false);
    if (!result.ok) {
      setConfirmError(errorText(result.error, { user_not_found: '未找到该用户。' }));
      return;
    }
    setProfileAction(null);
  }

  async function unblock() {
    setActionError('');
    const result = await runRelationWrite({
      key: `contact-unblock:${userId}`,
      targetId: userId,
      segments: ['blocks'],
      blocksSending: false,
      write: () => unblockContact(userId),
    });
    if (!result.ok) setActionError(errorText(result.error));
  }

  function openRemark() {
    setRemarkValue(relation?.remark ?? '');
    setRemarkError('');
    setProfileAction('remark');
  }

  async function saveRemark() {
    if (remarkBusy) return;
    if (Array.from(remarkValue).length > 60) {
      setRemarkError('备注不能超过 60 个字符。');
      return;
    }
    setRemarkBusy(true);
    setRemarkError('');
    const result = await runRelationWrite({
      key: `contact-remark:${userId}`,
      targetId: userId,
      segments: ['contacts'],
      blocksSending: false,
      write: () => setContactRemark(userId, remarkValue),
    });
    setRemarkBusy(false);
    if (!result.ok) {
      setRemarkError(errorText(result.error, { friendship_required: '你们当前不是好友。' }));
      return;
    }
    setProfileAction(null);
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className={cn('flex min-h-[64px] shrink-0 items-center gap-2 border-b bg-background px-3 py-2 sm:px-4', headerClassName)}>
        {onBack && (
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className={`h-11 w-11 ${backMode === 'narrow' ? 'sm:hidden' : ''}`}
            aria-label={backLabel}
            onClick={onBack}
          >
            <ArrowLeft aria-hidden="true" />
          </Button>
        )}
        <h2 ref={headingRef} tabIndex={-1} className="min-w-0 flex-1 truncate text-base font-semibold focus-visible:outline-ring">{title}</h2>
        {showFriendActions && (
          <DropdownMenu modal={false}>
            <DropdownMenuTrigger asChild>
              <Button ref={moreActionsRef} type="button" variant="ghost" size="icon" aria-label="更多联系人操作" disabled={relationDisabled}>
                <Ellipsis aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" onCloseAutoFocus={event => { if (profileAction) event.preventDefault(); }}>
              <DropdownMenuItem onSelect={openRemark}>
                <Pencil aria-hidden="true" />编辑备注
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => setProfileAction('privacy')}>
                <Shield aria-hidden="true" />朋友圈权限
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem variant="destructive" onSelect={() => { setConfirmError(''); setProfileAction('remove'); }}>
                <UserMinus aria-hidden="true" />解除好友
              </DropdownMenuItem>
              <DropdownMenuItem variant="destructive" onSelect={() => { setConfirmError(''); setProfileAction('block'); }}>
                <ShieldOff aria-hidden="true" />加入黑名单
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>
      <div className="relative flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4 sm:p-5">
        {profile.isPending ? (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载资料…
          </p>
        ) : (
          <ProfileCard
            profile={profile.data ?? null}
            remark={relation?.remark ?? null}
            state={profileState}
            onRetry={() => void profile.refetch()}
            presence={!self ? <PresenceLine userId={userId} announce /> : undefined}
          />
        )}
        {failedGuards.length > 0 && (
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
        {pendingGuard && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在更新…
          </p>
        )}
        {actionError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>操作失败</AlertTitle>
            <AlertDescription>{actionError}</AlertDescription>
          </Alert>
        )}
        {self ? (
          <p className="text-sm text-muted-foreground">这是你自己。</p>
        ) : relationPending ? (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在确认联系人状态…
          </p>
        ) : relationError ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法确认联系人状态</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              无法读取联系人关系，请稍后重试。
              <Button type="button" variant="outline" className="h-11" onClick={() => void retryRelation()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        ) : relation ? (
          <>
            {relation.kind === 'blocked' && (
              <section className="flex flex-col gap-3" aria-label="黑名单状态">
                <Alert>
                  <AlertTitle>已加入黑名单</AlertTitle>
                  <AlertDescription>解除黑名单不会恢复好友关系或旧备注。</AlertDescription>
                </Alert>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    className="h-11"
                    disabled={relationDisabled}
                    onClick={() => void unblock()}
                  >
                    <ShieldOff aria-hidden="true" />移出黑名单
                  </Button>
                </div>
              </section>
            )}
            {relation.kind === 'friend' && (
              <Button
                type="button"
                className="h-11 self-start"
                disabled={relationDisabled || messagePending}
                aria-busy={messagePending}
                onClick={() => void openDirect()}
              >
                {messagePending
                  ? <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
                  : <MessageCircle aria-hidden="true" />}
                发消息
              </Button>
            )}
            {relation.kind === 'incoming' && (
              <Alert role="status">
                <AlertTitle>对方已发送好友申请</AlertTitle>
                <AlertDescription>请前往“新的朋友”接受或拒绝。</AlertDescription>
              </Alert>
            )}
            {relation.kind === 'outgoing' && (
              <Alert role="status">
                <AlertTitle>好友申请已发送</AlertTitle>
                <AlertDescription>等待对方接受。</AlertDescription>
              </Alert>
            )}
            {relation.kind === 'none' && (
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  className="h-11"
                  disabled={relationDisabled}
                  onClick={() => setAddFriendOpen(true)}
                >
                  <UserPlus aria-hidden="true" />添加朋友
                </Button>
              </div>
            )}
          </>
        ) : null}
      </div>
      {showFriendActions && (
        <MomentsPrivacyDialog
          targetUserId={userId}
          open={profileAction === 'privacy'}
          onOpenChange={value => { if (!value) setProfileAction(null); }}
          onCloseAutoFocus={restoreActionFocus}
        />
      )}
      <ConfirmDialog
        open={profileAction === 'remove'}
        onOpenChange={value => { if (!value) setProfileAction(null); }}
        onCloseAutoFocus={restoreActionFocus}
        title="解除好友"
        description="解除后将不再互为好友，双方备注会被清除；聊天记录和共同群聊仍会保留。"
        confirmLabel="解除好友"
        destructive
        pending={confirmBusy}
        error={confirmError}
        onConfirm={() => void confirmRemove()}
      />
      <ConfirmDialog
        open={profileAction === 'block'}
        onOpenChange={value => { if (!value) setProfileAction(null); }}
        onCloseAutoFocus={restoreActionFocus}
        title="加入黑名单"
        description="加入黑名单会解除好友关系并从通讯录移除，同时会清理双方备注和未处理的好友申请；聊天记录和共同群聊会保留。"
        confirmLabel="加入黑名单"
        destructive
        pending={confirmBusy}
        error={confirmError}
        onConfirm={() => void confirmBlock()}
      />
      <Dialog open={profileAction === 'remark'} onOpenChange={value => { if (!remarkBusy && !value) setProfileAction(null); }}>
        <DialogContent className="sm:max-w-md" closeLabel="关闭备注" onCloseAutoFocus={restoreActionFocus}>
          <DialogHeader>
            <DialogTitle>编辑备注</DialogTitle>
            <DialogDescription>备注仅你自己可见；留空可清除备注。</DialogDescription>
          </DialogHeader>
          {remarkError && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>无法保存备注</AlertTitle>
              <AlertDescription>{remarkError}</AlertDescription>
            </Alert>
          )}
          <div className="flex flex-col gap-2">
            <Label htmlFor={`remark-${userId}`}>备注</Label>
            <Input
              id={`remark-${userId}`}
              className="h-11"
              maxLength={60}
              disabled={remarkBusy}
              value={remarkValue}
              onChange={event => setRemarkValue(event.target.value)}
            />
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" className="h-11" disabled={remarkBusy} onClick={() => setProfileAction(null)}>
              取消
            </Button>
            <Button type="button" className="h-11" disabled={remarkBusy} aria-busy={remarkBusy} onClick={() => void saveRemark()}>
              {remarkBusy ? '保存中…' : '保存'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <AddFriendDialog open={addFriendOpen} onOpenChange={setAddFriendOpen} targetId={userId} />
    </div>
  );
}
