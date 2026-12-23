import { useQuery } from '@tanstack/react-query';
import { Users } from 'lucide-react';
import { useRef, useState } from 'react';
import { getCallParticipants } from '../../shared/api/chat';
import { createClientMsgId } from '../../shared/lib/random-id';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, DialogTrigger } from '../../shared/ui/dialog';
import { chatKeys } from '../chat/query-keys';
import { useMembers, useProfile } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';

function MemberName({ userId }: { userId: string }) {
  const profile = useProfile(userId);
  return <span className="min-w-0 truncate">{profile.data?.display_name || profile.data?.username || userId}</span>;
}

export function CallMemberPicker({ roomId, excluded, limit, submitLabel, onSubmit }: {
  roomId: string;
  excluded: ReadonlySet<string>;
  limit: number;
  submitLabel: string;
  onSubmit: (commandId: string, memberIds: string[]) => Promise<void>;
}) {
  const members = useMembers(roomId);
  const [selected, setSelected] = useState<string[]>([]);
  const [pending, setPending] = useState(false);
  const [morePending, setMorePending] = useState(false);
  const [error, setError] = useState('');
  const attempt = useRef<{ selection: string; commandId: string }>(null);
  const options = (members.data?.items ?? []).filter(({ user_id }) => !excluded.has(user_id));
  const chosen = selected.filter(id => options.some(member => member.user_id === id));

  async function submit() {
    if (pending || !chosen.length || chosen.length > limit) return;
    const selection = [...chosen].sort();
    const fingerprint = selection.join(',');
    if (attempt.current?.selection !== fingerprint) {
      attempt.current = { selection: fingerprint, commandId: createClientMsgId() };
    }
    setPending(true);
    setError('');
    try {
      await onSubmit(attempt.current.commandId, selection);
    } catch {
      setError('无法发出邀请，请重试。');
    } finally {
      setPending(false);
    }
  }

  async function loadMore() {
    setMorePending(true);
    setError('');
    try {
      await chatSession.loadMoreMembers(roomId);
    } catch {
      setError('无法加载更多群成员。');
    } finally {
      setMorePending(false);
    }
  }

  return <div className="grid min-w-0 gap-3">
    {members.isPending && <p role="status">正在加载群成员</p>}
    {members.isError && <Button variant="outline" className="min-h-11" onClick={() => void members.refetch()}>重新加载群成员</Button>}
    {members.isSuccess && options.length === 0 && !members.data.hasMore && <p role="status">没有可邀请的成员</p>}
    {options.length > 0 && <div aria-label="可邀请成员" className="grid max-h-[45dvh] gap-1 overflow-y-auto p-1">
      {options.map(({ user_id }) => {
        const checked = chosen.includes(user_id);
        return <Button key={user_id} type="button" aria-pressed={checked} variant={checked ? 'secondary' : 'ghost'}
          className="min-h-11 justify-start" disabled={pending || (!checked && chosen.length >= limit)}
          onClick={() => setSelected(checked ? chosen.filter(id => id !== user_id) : [...chosen, user_id])}>
          <MemberName userId={user_id} />
        </Button>;
      })}
    </div>}
    {members.data?.hasMore && <Button variant="outline" className="min-h-11" disabled={morePending || pending}
      onClick={() => void loadMore()}>加载更多群成员</Button>}
    {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    <Button className="min-h-11 justify-self-end" disabled={pending || !chosen.length || chosen.length > limit}
      onClick={() => void submit()}>{submitLabel}</Button>
  </div>;
}

const participantStatus = { invited: '已邀请', joining: '正在加入', joined: '通话中' };

export function GroupCallMembers({ callId, callVersion, roomId, aclVersion, userId }: {
  callId: string;
  callVersion: number;
  roomId: string;
  aclVersion: number;
  userId: string;
}) {
  const [open, setOpen] = useState(false);
  const [inviting, setInviting] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [error, setError] = useState('');
  const removals = useRef(new Map<string, string>());
  const participants = useQuery({
    queryKey: [...chatKeys.callParticipants(callId), userId, callVersion, aclVersion],
    queryFn: () => getCallParticipants(callId),
    enabled: open,
    retry: false,
    staleTime: 0,
    gcTime: 0,
  });
  const roster = participants.data;
  const available = 16 - (roster?.items.length ?? 16);

  async function remove(id: string) {
    if (removing) return;
    let commandId = removals.current.get(id);
    if (!commandId) {
      commandId = createClientMsgId();
      removals.current.set(id, commandId);
    }
    setRemoving(id);
    setError('');
    try {
      await chatSession.manageCallParticipants(callId, commandId, { userId: id });
      removals.current.delete(id);
    } catch {
      setError('无法移除成员，请重试。');
    } finally {
      setRemoving(null);
    }
  }

  return <Dialog open={open} onOpenChange={next => {
    setOpen(next);
    if (!next) {
      setInviting(false);
      setError('');
    }
  }}>
    <DialogTrigger asChild>
      <Button type="button" variant="outline" className="min-h-11"><Users aria-hidden="true" />通话成员</Button>
    </DialogTrigger>
    <DialogContent>
      <DialogHeader>
        <DialogTitle>{inviting ? '邀请群成员' : '通话成员'}</DialogTitle>
        <DialogDescription className="sr-only">查看参与状态或管理当前群通话席位</DialogDescription>
      </DialogHeader>
      {participants.isPending && <p role="status">正在加载通话成员</p>}
      {participants.isError && <Button variant="outline" className="min-h-11" onClick={() => void participants.refetch()}>重新加载通话成员</Button>}
      {participants.isSuccess && (inviting ? <>
        {roster?.can_manage && available > 0 && <CallMemberPicker roomId={roomId}
          excluded={new Set([userId, ...roster.items.map(item => item.user_id)])} limit={available} submitLabel="发出邀请"
          onSubmit={async (commandId, inviteUserIds) => {
            await chatSession.manageCallParticipants(callId, commandId, { inviteUserIds });
            setInviting(false);
          }} />}
        <Button variant="outline" className="min-h-11" onClick={() => setInviting(false)}>返回通话成员</Button>
      </> : <>
        <ul className="grid max-h-[45dvh] gap-1 overflow-y-auto p-1" aria-label="参与者">
          {roster?.items.map(item => <li key={item.user_id} className="flex min-h-11 items-center gap-2">
            <MemberName userId={item.user_id} />
            <span className="ml-auto shrink-0 text-sm">{participantStatus[item.state]}</span>
            {roster.can_manage && item.user_id !== userId && <Button variant="outline" className="min-h-11"
              disabled={Boolean(removing)} onClick={() => void remove(item.user_id)}>移出通话</Button>}
          </li>)}
        </ul>
        {roster?.can_manage && available > 0 && <Button className="min-h-11 justify-self-end"
          onClick={() => setInviting(true)}>邀请群成员</Button>}
      </>)}
      {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    </DialogContent>
  </Dialog>;
}
