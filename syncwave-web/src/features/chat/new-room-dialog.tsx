import { useState, type FormEvent } from 'react';
import { LoaderCircle, Users } from 'lucide-react';
import { ChatApiError } from '../../shared/api/chat';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { FriendPicker } from '../contacts/friend-picker';
import { useChatStore } from './chat-store';
import { errorText } from './format';
import { useContacts } from './queries';
import { chatSession } from './session-runtime';

export function NewRoomDialog({
  open,
  onOpenChange,
  onRestoreFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  currentUserId: string;
  onRestoreFocus?: () => void;
}) {
  const contacts = useContacts(open);
  const [mode, setMode] = useState<'direct' | 'group'>('direct');
  const [directId, setDirectId] = useState<string | null>(null);
  const [groupIds, setGroupIds] = useState<string[]>([]);
  const [groupName, setGroupName] = useState('');
  const [createPending, setCreatePending] = useState(false);
  const [error, setError] = useState('');

  function reset() {
    setMode('direct');
    setDirectId(null);
    setGroupIds([]);
    setGroupName('');
    setCreatePending(false);
    setError('');
  }

  function close() {
    onOpenChange(false);
    reset();
  }

  function switchMode(next: 'direct' | 'group') {
    setMode(next);
    setDirectId(null);
    setGroupIds([]);
    setError('');
  }

  function toggleGroupFriend(userId: string) {
    setError('');
    setGroupIds(current => {
      if (current.includes(userId)) return current.filter(id => id !== userId);
      if (current.length >= 499) {
        setError('最多选择 499 位好友。');
        return current;
      }
      return [...current, userId];
    });
  }

  function handlePick(userId: string) {
    setError('');
    if (mode === 'direct') {
      setDirectId(userId);
    } else {
      toggleGroupFriend(userId);
    }
  }

  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (createPending) return;
    setError('');
    const name = groupName.trim();
    if (mode === 'direct') {
      if (!directId) {
        setError('请选择一位好友。');
        return;
      }
    } else {
      const length = Array.from(name).length;
      if (length < 1 || length > 60) {
        setError('群聊名称需要 1–60 个字符。');
        return;
      }
      if (groupIds.length === 0) {
        setError('请至少选择一位好友。');
        return;
      }
    }
    setCreatePending(true);
    try {
      const created = await chatSession.createRoom(mode === 'direct'
        ? { type: 'direct', member_ids: [directId!] }
        : { type: 'group', name, member_ids: groupIds });
      useChatStore.getState().setWorkspace('messages');
      useChatStore.getState().setSelectedRoom(created.id);
      close();
    } catch (createError) {
      setError(errorText(createError, {
        friendship_required: mode === 'direct' ? '对方已不是你的好友，无法发起私聊。' : '只能选择自己的好友。',
        room_member_limit: '群成员已达上限。',
        invalid_member: '所选好友无效。',
      }));
      if (createError instanceof ChatApiError && (createError.status === 403 || createError.status === 409)) {
        void chatSession.confirmAuthoritative(['contacts', 'friend_requests', 'blocks']).catch(() => {});
      }
    } finally {
      setCreatePending(false);
    }
  }

  const orderedContacts = contacts.data ?? [];
  const selectedIds = mode === 'direct' ? (directId ? [directId] : []) : groupIds;

  return (
    <Dialog open={open} onOpenChange={value => { if (!value) close(); else onOpenChange(true); }}>
      <DialogContent
        className="max-h-[85vh] overflow-y-auto sm:max-w-lg"
        closeLabel="关闭新建会话"
        onCloseAutoFocus={event => { event.preventDefault(); onRestoreFocus?.(); }}
      >
        <DialogHeader>
          <DialogTitle>新建会话</DialogTitle>
          <DialogDescription>从好友中选择联系人或群成员。</DialogDescription>
        </DialogHeader>
        <form className="flex flex-col gap-4" onSubmit={create}>
          <div className="flex gap-2" role="group" aria-label="会话类型">
            <Button
              type="button"
              variant={mode === 'direct' ? 'secondary' : 'outline'}
              className="h-11 flex-1"
              aria-pressed={mode === 'direct'}
              disabled={createPending}
              onClick={() => switchMode('direct')}
            >
              私聊
            </Button>
            <Button
              type="button"
              variant={mode === 'group' ? 'secondary' : 'outline'}
              className="h-11 flex-1"
              aria-pressed={mode === 'group'}
              disabled={createPending}
              onClick={() => switchMode('group')}
            >
              群聊
            </Button>
          </div>
          {mode === 'group' && (
            <div className="flex flex-col gap-2">
              <Label htmlFor="new-room-name">群聊名称</Label>
              <Input
                id="new-room-name"
                className="h-11"
                maxLength={60}
                value={groupName}
                onChange={event => setGroupName(event.target.value)}
                disabled={createPending}
              />
            </div>
          )}
          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between gap-2">
              <Label>选择好友</Label>
              {contacts.isSuccess && orderedContacts.length > 0 && (
                <span className="text-xs text-muted-foreground" role="status">
                  {mode === 'direct'
                    ? directId ? '已选择 1 位好友' : '请选择 1 位好友'
                    : `已选择 ${groupIds.length} 位好友`}
                </span>
              )}
            </div>
            {contacts.isPending && (
              <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                正在加载通讯录…
              </p>
            )}
            {contacts.isError && (
              <Alert variant="destructive" role="alert">
                <AlertTitle>无法加载好友</AlertTitle>
                <AlertDescription className="flex flex-col items-start gap-2">
                  {errorText(contacts.error)}
                  <Button type="button" variant="outline" className="h-11" onClick={() => void contacts.refetch()}>
                    重试
                  </Button>
                </AlertDescription>
              </Alert>
            )}
            {contacts.isSuccess && orderedContacts.length === 0 && (
              <Empty className="border">
                <EmptyHeader>
                  <EmptyMedia variant="icon"><Users aria-hidden="true" /></EmptyMedia>
                  <EmptyTitle>暂无好友</EmptyTitle>
                </EmptyHeader>
                <EmptyContent>
                  <p className="text-sm text-muted-foreground">请先到通讯录添加朋友。</p>
                  <Button
                    type="button"
                    variant="outline"
                    className="h-11"
                    onClick={() => {
                      close();
                      useChatStore.getState().setWorkspace('contacts');
                    }}
                  >
                    打开通讯录
                  </Button>
                </EmptyContent>
              </Empty>
            )}
            {contacts.isSuccess && orderedContacts.length > 0 && (
              <FriendPicker
                contacts={orderedContacts}
                selectedIds={selectedIds}
                onSelect={handlePick}
                ariaLabel={mode === 'direct' ? '选择一位好友' : '选择群成员'}
              />
            )}
          </div>
          {error && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>无法新建会话</AlertTitle>
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" className="h-11" disabled={createPending} onClick={close}>
              取消
            </Button>
            <Button
              type="submit"
              className="h-11"
              disabled={createPending || !contacts.isSuccess ||
                (mode === 'direct' ? !directId : !groupName.trim() || groupIds.length === 0)}
            >
              {createPending && <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
              {createPending ? '创建中…' : mode === 'direct' ? '开始私聊' : '创建群聊'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
