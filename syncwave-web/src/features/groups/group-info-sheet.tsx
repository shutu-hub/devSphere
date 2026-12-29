import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { LoaderCircle, MoreHorizontal } from 'lucide-react';
import { ChatApiError } from '../../shared/api/chat';
import type { ContactView, RoomMemberView, RoomSummary } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Badge } from '../../shared/ui/badge';
import { Button } from '../../shared/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '../../shared/ui/dropdown-menu';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
} from '../../shared/ui/sheet';
import { Textarea } from '../../shared/ui/textarea';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { ContactProfilePanel } from '../contacts/contact-profile';
import { FriendPicker } from '../contacts/friend-picker';
import { contactName, remarkFor, sortedContacts } from '../contacts/model';
import { errorText, isMuted } from '../chat/format';
import { normalizeRole } from '../chat/model/rooms';
import { useContacts, useMembers, useProfile, useRoomInfo } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import { UserAvatar } from '@/shared/components/user-avatar';
import { GroupAvatarSection } from './group-avatar-section';
import { PresenceLine } from '../presence/presence-line';
import { usePresenceTargets } from '../presence/presence-runtime';

type ConfirmState =
  | { kind: 'remove'; member: RoomMemberView }
  | { kind: 'exit' }
  | { kind: 'transfer'; member: RoomMemberView }
  | { kind: 'mute-all'; value: boolean }
  | { kind: 'disband' }
  | null;

type ErrorRetry = 'none' | 'group' | 'sync';

const OVERRIDES = {
  friendship_required: '你们当前不是好友，无法邀请。',
  member_exists: '对方已在群聊中。',
  room_member_limit: '群成员已达上限。',
  membership_epoch_conflict: '成员状态已变化，请刷新后重试。',
  acl_version_conflict: '群状态已变化，请刷新后重试。',
  profile_version_conflict: '群资料已更新，请刷新后重试。',
  owner_cannot_leave: '群主需先转让群主或解散群聊。',
  owner_cannot_be_removed: '群主不能被移除。',
  owner_cannot_be_muted: '群主不能被禁言。',
  not_group_room: '仅群聊支持此操作。',
  direct_members_immutable: '该会话不支持此操作。',
  forbidden: '没有权限执行此操作。',
  not_room_member: '你已不在该群聊中。',
};

export function GroupProfileSection({
  room,
  canEdit,
  onStatus,
  onError,
  idPrefix = '',
}: {
  room: RoomSummary;
  canEdit: boolean;
  onStatus: (message: string) => void;
  onError: (message: string, retry: ErrorRetry) => void;
  idPrefix?: string;
}) {
  const info = useRoomInfo(room.id, true);
  const [editing, setEditing] = useState(false);
  const [draftName, setDraftName] = useState('');
  const [draftAnnouncement, setDraftAnnouncement] = useState('');
  const [baseVersion, setBaseVersion] = useState(0);
  const [saving, setSaving] = useState(false);
  const [localError, setLocalError] = useState('');

  const infoStale = Boolean(info.data && info.data.profileVersion < room.profile_version);
  const latestVersion = Math.max(room.profile_version, info.data?.profileVersion ?? 0);
  const conflict = editing && latestVersion > baseVersion;
  const announcement = info.data?.announcement;
  const canStartEdit = canEdit && info.isSuccess && !info.isError && !infoStale && !info.isFetching;

  function startEdit() {
    if (!canStartEdit) return;
    setDraftName(room.name ?? '');
    setDraftAnnouncement(info.data?.announcement ?? '');
    setBaseVersion(latestVersion);
    setLocalError('');
    setEditing(true);
  }

  function loadLatest() {
    if (info.isFetching) return;
    if (!info.data) {
      void info.refetch();
      return;
    }
    setDraftName(room.name ?? '');
    setDraftAnnouncement(info.data.announcement);
    setBaseVersion(latestVersion);
    setLocalError('');
  }

  async function save() {
    if (saving || conflict) return;
    const name = draftName.trim();
    const nameLength = Array.from(name).length;
    const announcementLength = Array.from(draftAnnouncement).length;
    if (nameLength < 1 || nameLength > 60) {
      setLocalError('群聊名称需要 1–60 个字符。');
      return;
    }
    if (announcementLength > 500) {
      setLocalError('群公告不能超过 500 个字符。');
      return;
    }
    const previousName = room.name ?? '';
    const previousAnnouncement = info.data?.announcement ?? '';
    const changedName = name !== previousName ? name : undefined;
    const changedAnnouncement = draftAnnouncement !== previousAnnouncement ? draftAnnouncement : undefined;
    if (changedName === undefined && changedAnnouncement === undefined) {
      setLocalError('请修改群聊名称或群公告。');
      return;
    }
    setSaving(true);
    setLocalError('');
    try {
      const detail = await chatSession.updateRoomProfile(room.id, {
        expectedProfileVersion: baseVersion,
        ...(changedName !== undefined ? { name: changedName } : {}),
        ...(changedAnnouncement !== undefined ? { announcement: changedAnnouncement } : {}),
      });
      setBaseVersion(detail.profile_version);
      setDraftName(detail.name ?? '');
      setDraftAnnouncement(detail.announcement);
      setEditing(false);
      onStatus('群资料已保存。');
      onError('', 'none');
      void info.refetch();
    } catch (error) {
      const text = errorText(error, OVERRIDES);
      setLocalError(text);
      if (error instanceof ChatApiError && (error.status === 403 || error.status === 409)) {
        void info.refetch();
      }
    } finally {
      setSaving(false);
    }
  }

  return (
    <section className="flex flex-col gap-3" aria-labelledby={`${idPrefix}group-profile-title`}>
      <div className="flex items-center justify-between gap-2">
        <h3 id={`${idPrefix}group-profile-title`} className="text-sm font-semibold">群资料</h3>
        {canEdit && !editing && (
          <Button type="button" variant="outline" className="h-11" disabled={!canStartEdit} onClick={startEdit}>
            编辑群资料
          </Button>
        )}
      </div>
      {info.isPending && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载群资料…
        </p>
      )}
      {info.isError && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>无法加载群公告</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {errorText(info.error)}
            <Button type="button" variant="outline" className="h-11" onClick={() => void info.refetch()}>
              重试
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {infoStale && (
        <Alert role="alert">
          <AlertTitle>群资料已更新</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            当前群公告可能不是最新内容。
            <Button type="button" variant="outline" className="h-11" disabled={info.isFetching} onClick={() => void info.refetch()}>
              刷新资料
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {!editing ? (
        <div className="flex flex-col gap-2">
          <div className="flex flex-col gap-1">
            <p className="text-xs text-muted-foreground">群聊名称</p>
            <p className="text-sm break-words whitespace-pre-wrap">{room.name || '群聊'}</p>
          </div>
          <div className="flex flex-col gap-1">
            <p className="text-xs text-muted-foreground">群公告</p>
            <p className="text-sm break-words whitespace-pre-wrap">
              {info.isSuccess ? (announcement || '暂无公告') : info.isError ? '公告不可用' : '加载中…'}
            </p>
          </div>
        </div>
      ) : (
        <form
          className="flex flex-col gap-3"
          onSubmit={event => { event.preventDefault(); void save(); }}
        >
          {conflict && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>群资料已更新，请刷新后重试。</AlertTitle>
              <AlertDescription className="flex flex-col items-start gap-2">
                你的修改基于较早的群资料版本，保存已停用。
                <Button type="button" variant="outline" className="h-11" disabled={info.isFetching} onClick={loadLatest}>
                  载入最新内容
                </Button>
              </AlertDescription>
            </Alert>
          )}
          {localError && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>无法保存群资料</AlertTitle>
              <AlertDescription>{localError}</AlertDescription>
            </Alert>
          )}
          <div className="flex flex-col gap-2">
            <Label htmlFor={`${idPrefix}group-name-input`}>群聊名称</Label>
            <Input
              id={`${idPrefix}group-name-input`}
              className="h-11"
              maxLength={60}
              disabled={saving || conflict}
              value={draftName}
              onChange={event => setDraftName(event.target.value)}
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor={`${idPrefix}group-announcement-input`}>群公告</Label>
            <Textarea
              id={`${idPrefix}group-announcement-input`}
              rows={4}
              maxLength={500}
              className="min-h-24"
              disabled={saving || conflict}
              value={draftAnnouncement}
              onChange={event => setDraftAnnouncement(event.target.value)}
            />
            <p className="text-xs text-muted-foreground">最多 500 个字符。</p>
          </div>
          <div className="flex flex-wrap justify-end gap-2">
            <Button type="button" variant="outline" className="h-11" disabled={saving} onClick={() => { setEditing(false); setLocalError(''); }}>
              取消
            </Button>
            <Button type="submit" className="h-11" disabled={saving || conflict} aria-busy={saving}>
              {saving ? '保存中…' : '保存修改'}
            </Button>
          </div>
        </form>
      )}
    </section>
  );
}

function MemberRow({
  member,
  room,
  currentUserId,
  remark,
  viewerRole,
  busy,
  onOpenProfile,
  onMute,
  onToggleRole,
  onRemove,
  onTransfer,
  onExit,
}: {
  member: RoomMemberView;
  room: RoomSummary;
  currentUserId: string;
  remark: string | null;
  viewerRole: 'owner' | 'admin' | 'member';
  busy: boolean;
  onOpenProfile: (member: RoomMemberView) => void;
  onMute: (member: RoomMemberView) => void;
  onToggleRole: (member: RoomMemberView) => void;
  onRemove: (member: RoomMemberView) => void;
  onTransfer: (member: RoomMemberView) => void;
  onExit: () => void;
}) {
  const profile = useProfile(member.user_id);
  const self = member.user_id === currentUserId;
  const targetRole = normalizeRole(member.role);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = self ? '你' : contactName(profile.data, remark, state);
  const muted = isMuted(member.muted_until);
  const active = room.status === 'active' && room.type === 'group';
  const actions: Array<{ id: string; label: string; destructive?: boolean; run: () => void }> = [];
  if (active) {
    if (!self) {
      if (viewerRole === 'owner' && targetRole !== 'owner') {
        actions.push({ id: 'mute', label: muted ? '解除禁言' : '禁言 24 小时', run: () => onMute(member) });
        actions.push({ id: 'role', label: targetRole === 'admin' ? '取消管理员' : '设为管理员', run: () => onToggleRole(member) });
        actions.push({ id: 'transfer', label: '转让群主', destructive: true, run: () => onTransfer(member) });
        actions.push({ id: 'remove', label: '移除成员', destructive: true, run: () => onRemove(member) });
      } else if (viewerRole === 'admin' && targetRole === 'member') {
        actions.push({ id: 'mute', label: muted ? '解除禁言' : '禁言 24 小时', run: () => onMute(member) });
        actions.push({ id: 'remove', label: '移除成员', destructive: true, run: () => onRemove(member) });
      }
    } else if (viewerRole !== 'owner') {
      actions.push({ id: 'exit', label: '退出群聊', destructive: true, run: onExit });
    }
  }
  return (
    <div className="flex items-start gap-2 rounded-lg border p-2" data-member-id={member.user_id}>
      <UserAvatar profile={profile.data ?? null} />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5">
          <Button
            type="button"
            variant="ghost"
            className="h-11 min-w-11 max-w-full justify-start px-1 text-left"
            data-member-profile={member.user_id}
            aria-label={`查看${name}的资料`}
            onClick={() => onOpenProfile(member)}
          >
            <span className="truncate text-sm font-medium">{name}</span>
          </Button>
          <Badge variant={targetRole === 'member' ? 'outline' : 'secondary'}>
            {targetRole === 'owner' ? '群主' : targetRole === 'admin' ? '管理员' : '成员'}
          </Badge>
          {muted && <Badge variant="outline">已禁言</Badge>}
        </div>
        <p className="truncate px-1 text-xs text-muted-foreground">
          {profile.data ? `@${profile.data.username}` : state === 'error' ? '资料暂不可用' : '加载中…'}
        </p>
        <PresenceLine userId={member.user_id} className="mt-0.5 px-1" />
      </div>
      {actions.length > 0 && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="h-11 w-11 shrink-0"
              disabled={busy}
              aria-label={`成员操作：${name}`}
            >
              <MoreHorizontal aria-hidden="true" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {actions.map(action => (
              <DropdownMenuItem
                key={action.id}
                variant={action.destructive ? 'destructive' : 'default'}
                onSelect={action.run}
              >
                {action.label}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </div>
  );
}

function MemberListRow({
  start,
  index,
  measureElement,
  children,
}: {
  start: number;
  index: number;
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
    <div ref={ref} data-index={index} className="absolute top-0 left-0 w-full px-1 pb-2">
      {children}
    </div>
  );
}

export function GroupInfoSheet({
  open,
  onOpenChange,
  room,
  currentUserId,
  onRestoreFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  room: RoomSummary;
  currentUserId: string;
  onRestoreFocus?: () => void;
}) {
  const members = useMembers(room.id, open);
  const contacts = useContacts(open);
  const infoQuery = useRoomInfo(room.id, open);
  const [profileUserId, setProfileUserId] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);
  const [confirmError, setConfirmError] = useState('');
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [errorRetry, setErrorRetry] = useState<ErrorRetry>('none');
  const [status, setStatus] = useState('');
  const [morePending, setMorePending] = useState(false);
  const [moreError, setMoreError] = useState('');
  const membersHeadingRef = useRef<HTMLHeadingElement>(null);
  const viewerRole = normalizeRole(room.membership.role);
  const active = room.status === 'active' && room.type === 'group';
  const canEditProfile = active && viewerRole !== 'member';

  const memberItems = useMemo(() => members.data?.items ?? [], [members.data]);
  const memberIds = useMemo(() => memberItems.map(member => member.user_id), [memberItems]);
  usePresenceTargets(open ? memberIds : []);
  const memberIdSet = useMemo(() => new Set(memberItems.map(member => member.user_id)), [memberItems]);
  const availableFriends = useMemo(() => {
    return sortedContacts(contacts.data ?? []).filter(contact =>
      contact.user_id !== currentUserId && !memberIdSet.has(contact.user_id));
  }, [contacts.data, currentUserId, memberIdSet]);
  const inviteDisabledIds = useMemo(() => {
    if (!busyKey?.startsWith('invite:')) return undefined;
    return new Set(availableFriends.map(contact => contact.user_id));
  }, [availableFriends, busyKey]);

  function showStatus(message: string) {
    setStatus(message);
    setError('');
    setErrorRetry('none');
  }

  function showError(message: string, retry: ErrorRetry = 'none') {
    setError(message);
    setErrorRetry(retry);
    setStatus('');
  }

  async function refreshGroup() {
    try {
      await Promise.all([members.refetch(), infoQuery.refetch()]);
    } catch {
      // Query error states surface the real failure.
    }
  }

  async function retrySyncRemoval() {
    setError('');
    setErrorRetry('none');
    try {
      await chatSession.confirmAuthoritative(['control', 'rooms']);
    } catch (caught) {
      showError(errorText(caught, OVERRIDES), 'sync');
    }
  }

  async function retryGroup() {
    setError('');
    setErrorRetry('none');
    await refreshGroup();
  }

  function restoreFocusIfLost() {
    requestAnimationFrame(() => {
      const activeElement = document.activeElement;
      if (!activeElement || activeElement === document.body) {
        membersHeadingRef.current?.focus();
      }
    });
  }

  async function handleGroupError(caught: unknown) {
    showError(errorText(caught, OVERRIDES));
    if (caught instanceof ChatApiError && (caught.status === 403 || caught.status === 409)) {
      await refreshGroup();
    }
  }

  async function mutateMember(
    key: string,
    action: () => Promise<{ refreshError: ChatApiError | null }>,
    success: string,
  ) {
    if (busyKey || confirmBusy) return;
    setBusyKey(key);
    setStatus('');
    setError('');
    setErrorRetry('none');
    try {
      const result = await action();
      if (result.refreshError) {
        showError('操作已提交，但成员列表未能更新。', 'group');
      } else {
        showStatus(success);
      }
    } catch (caught) {
      await handleGroupError(caught);
    } finally {
      setBusyKey(null);
    }
  }

  async function invite(userId: string) {
    await mutateMember(
      `invite:${userId}`,
      () => chatSession.addRoomMember(room.id, userId),
      '已邀请好友加入群聊。',
    );
    void infoQuery.refetch();
    restoreFocusIfLost();
  }

  async function confirmAction() {
    if (!confirm || confirmBusy) return;
    setConfirmBusy(true);
    setConfirmError('');
    try {
      if (confirm.kind === 'remove') {
        const result = await chatSession.removeRoomMember(
          room.id, confirm.member.user_id, confirm.member.membership_epoch,
        );
        if (result.refreshError) {
          setConfirm(null);
          showError('操作已提交，但成员列表未能更新。', 'group');
        } else {
          setConfirm(null);
          showStatus('已移除成员。');
          void infoQuery.refetch();
          restoreFocusIfLost();
        }
      } else if (confirm.kind === 'transfer') {
        const result = await chatSession.transferRoomOwnership(
          room.id, confirm.member.user_id, room.acl_version,
        );
        if (result.refreshError) {
          setConfirm(null);
          showError('操作已提交，但群资料未能更新。', 'group');
        } else {
          setConfirm(null);
          showStatus('已转让群主。');
        }
      } else if (confirm.kind === 'mute-all') {
        const result = await chatSession.setRoomMuteAll(room.id, confirm.value, room.acl_version);
        if (result.refreshError) {
          setConfirm(null);
          showError('操作已提交，但群资料未能更新。', 'group');
        } else {
          setConfirm(null);
          showStatus(confirm.value ? '已开启全员禁言。' : '已关闭全员禁言。');
        }
      } else if (confirm.kind === 'exit') {
        const result = await chatSession.removeRoomMember(
          room.id, currentUserId, room.membership.membership_epoch,
        );
        if (result.refreshError) {
          setConfirm(null);
          showError('已提交退出，群聊列表尚未更新。', 'sync');
        } else {
          setConfirm(null);
          showStatus('已退出群聊。');
        }
      } else if (confirm.kind === 'disband') {
        const result = await chatSession.disbandRoom(room.id, room.acl_version);
        if (result.refreshError) {
          setConfirm(null);
          showError('已提交解散，群聊列表尚未更新。', 'sync');
        } else {
          setConfirm(null);
          showStatus('已解散群聊。');
        }
      }
    } catch (caught) {
      setConfirmError(errorText(caught, OVERRIDES));
      if (caught instanceof ChatApiError && (caught.status === 403 || caught.status === 409)) {
        await refreshGroup();
      }
    } finally {
      setConfirmBusy(false);
    }
  }

  function prepareConfirm(next: Exclude<ConfirmState, null>) {
    if (busyKey || confirmBusy) return;
    setConfirmError('');
    setConfirm(next);
  }

  function openProfile(member: RoomMemberView) {
    setProfileUserId(member.user_id);
  }

  function closeProfile() {
    const targetId = profileUserId;
    setProfileUserId(null);
    requestAnimationFrame(() => {
      const target = targetId
        ? document.querySelector<HTMLButtonElement>(`[data-member-profile="${targetId}"]`)
        : null;
      if (target) target.focus();
      else membersHeadingRef.current?.focus();
    });
  }

  const confirmConfig = (() => {
    if (!confirm) return null;
    if (confirm.kind === 'remove') {
      return {
        title: '移除成员',
        description: '移除后，对方将无法继续查看或发送该群消息，需被重新邀请才能加入。',
        confirmLabel: '移除成员',
        destructive: true,
      };
    }
    if (confirm.kind === 'transfer') {
      return {
        title: '转让群主',
        description: '你将成为普通成员，对方成为新的群主。此后只有新群主可以任免管理员、开启全员禁言、转让或解散群聊。',
        confirmLabel: '转让群主',
        destructive: true,
      };
    }
    if (confirm.kind === 'mute-all') {
      return confirm.value
        ? {
          title: '开启全员禁言',
          description: '开启后，普通成员将无法发送新消息；群主和管理员不受影响。',
          confirmLabel: '开启全员禁言',
          destructive: true,
        }
        : {
          title: '关闭全员禁言',
          description: '关闭后，普通成员恢复发送新消息。',
          confirmLabel: '关闭全员禁言',
          destructive: false,
        };
    }
    if (confirm.kind === 'exit') {
      return {
        title: '退出群聊',
        description: '退出后将无法继续查看或发送该群消息，需被重新邀请才能加入。',
        confirmLabel: '退出群聊',
        destructive: true,
      };
    }
    return {
      title: '解散群聊',
      description: '解散后所有成员将被移出，群聊无法恢复，聊天记录不再可见。',
      confirmLabel: '解散群聊',
      destructive: true,
    };
  })();

  async function loadMore() {
    if (morePending) return;
    setMorePending(true);
    setMoreError('');
    try {
      await chatSession.loadMoreMembers(room.id);
    } catch (caught) {
      setMoreError(errorText(caught, OVERRIDES));
      if (caught instanceof ChatApiError && caught.code === 'acl_version_conflict') {
        void refreshGroup();
      }
    } finally {
      setMorePending(false);
    }
  }

  const overlays = (
    <>
      <ConfirmDialog
        open={confirm !== null}
        onOpenChange={value => { if (!value && !confirmBusy) setConfirm(null); }}
        title={confirmConfig?.title ?? ''}
        description={confirmConfig?.description ?? ''}
        confirmLabel={confirmConfig?.confirmLabel ?? '确认'}
        destructive={confirmConfig?.destructive}
        pending={confirmBusy}
        error={confirmError}
        onConfirm={() => void confirmAction()}
      />
      <Sheet
        open={open}
        onOpenChange={value => {
          if (!value) {
            setProfileUserId(null);
            setConfirm(null);
            setConfirmError('');
            setError('');
            setErrorRetry('none');
            setStatus('');
            setMoreError('');
            setBusyKey(null);
            setMorePending(false);
          }
          onOpenChange(value);
        }}
      >
        <SheetContent
          side="right"
          className="flex w-full flex-col gap-0 p-0 sm:max-w-[400px]"
          closeLabel="关闭群信息"
          onCloseAutoFocus={event => { event.preventDefault(); onRestoreFocus?.(); }}
        >
          <SheetHeader className="min-h-16 shrink-0 justify-center border-b px-5 py-3 pr-16">
            <SheetTitle className="text-lg">群信息</SheetTitle>
            <SheetDescription className="sr-only">群资料、成员与群管理</SheetDescription>
          </SheetHeader>
          {profileUserId !== null ? (
            <div className="flex min-h-0 flex-1 flex-col">
              <ContactProfilePanel
                userId={profileUserId}
                selfId={currentUserId}
                title="成员资料"
                backLabel="返回群成员"
                backMode="always"
                onBack={closeProfile}
              />
            </div>
          ) : (
            <div className="relative min-h-0 flex-1 overflow-y-auto">
              <div className="flex flex-col gap-5 px-5 py-4">
                {(error || status) && (
                  <div className="flex flex-col gap-2">
                    {error && (
                      <Alert variant="destructive" role="alert">
                        <AlertTitle>群操作失败</AlertTitle>
                        <AlertDescription className="flex flex-col items-start gap-2">
                          {error}
                          {errorRetry === 'group' && (
                            <Button type="button" variant="outline" className="h-11" onClick={() => void retryGroup()}>
                              重试刷新
                            </Button>
                          )}
                          {errorRetry === 'sync' && (
                            <Button type="button" variant="outline" className="h-11" onClick={() => void retrySyncRemoval()}>
                              重试刷新
                            </Button>
                          )}
                        </AlertDescription>
                      </Alert>
                    )}
                    {status && (
                      <p className="text-sm text-muted-foreground" role="status">{status}</p>
                    )}
                  </div>
                )}
                {infoQuery.isPending && members.isPending && (
                  <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                    <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    正在加载群信息…
                  </p>
                )}
                <GroupAvatarSection
                  room={room}
                  canEdit={canEditProfile}
                  onRefresh={refreshGroup}
                />
                <GroupProfileSection
                  room={room}
                  canEdit={canEditProfile}
                  onStatus={message => showStatus(message)}
                  onError={(message, retry) => {
                    if (message) showError(message, retry);
                    else { setError(''); setErrorRetry('none'); }
                  }}
                />
                <section className="flex flex-col gap-3" aria-labelledby="group-members-title">
                  <div className="flex items-center justify-between gap-2">
                    <h3
                      id="group-members-title"
                      ref={membersHeadingRef}
                      tabIndex={-1}
                      className="text-sm font-semibold outline-none"
                    >
                      群成员{infoQuery.data ? `（${infoQuery.data.memberCount}）` : ''}
                    </h3>
                  </div>
                  {members.isPending && (
                    <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                      <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                      正在加载成员…
                    </p>
                  )}
                  {members.isError && (
                    <Alert variant="destructive" role="alert">
                      <AlertTitle>成员不可用</AlertTitle>
                      <AlertDescription className="flex flex-col items-start gap-2">
                        {errorText(members.error)}
                        <Button type="button" variant="outline" className="h-11" onClick={() => void members.refetch()}>
                          重试
                        </Button>
                      </AlertDescription>
                    </Alert>
                  )}
                  {members.data && (
                    <>
                      {memberItems.length === 0 ? (
                        <p className="text-sm text-muted-foreground">暂无成员。</p>
                      ) : (
                        <MemberVirtualList
                          items={memberItems}
                          room={room}
                          currentUserId={currentUserId}
                          contacts={contacts.data}
                          viewerRole={viewerRole}
                          busy={busyKey !== null || confirmBusy}
                          onOpenProfile={openProfile}
                          onMute={member => void mutateMember(
                            `mute:${member.user_id}`,
                            () => chatSession.muteRoomMember(
                              room.id,
                              member.user_id,
                              member.membership_epoch,
                              isMuted(member.muted_until) ? null : new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString(),
                            ),
                            isMuted(member.muted_until) ? '已解除禁言。' : '已禁言 24 小时。',
                          )}
                          onToggleRole={member => void mutateMember(
                            `role:${member.user_id}`,
                            () => chatSession.setRoomMemberRole(
                              room.id,
                              member.user_id,
                              normalizeRole(member.role) === 'admin' ? 'member' : 'admin',
                              member.membership_epoch,
                            ),
                            normalizeRole(member.role) === 'admin' ? '已取消管理员。' : '已设为管理员。',
                          )}
                          onRemove={member => prepareConfirm({ kind: 'remove', member })}
                          onTransfer={member => prepareConfirm({ kind: 'transfer', member })}
                          onExit={() => prepareConfirm({ kind: 'exit' })}
                        />
                      )}
                      {members.data.hasMore && (
                        <Button type="button" variant="outline" className="h-11" disabled={morePending} aria-busy={morePending} onClick={() => void loadMore()}>
                          {morePending ? '加载中…' : '加载更多'}
                        </Button>
                      )}
                      {moreError && (
                        <Alert variant="destructive" role="alert">
                          <AlertTitle>无法加载更多成员</AlertTitle>
                          <AlertDescription className="flex flex-col items-start gap-2">
                            {moreError}
                            <Button type="button" variant="outline" className="h-11" onClick={() => void loadMore()}>
                              重试
                            </Button>
                          </AlertDescription>
                        </Alert>
                      )}
                    </>
                  )}
                </section>
                {active && (
                  <section className="flex flex-col gap-3" aria-labelledby="group-invite-title">
                    <h3 id="group-invite-title" className="text-sm font-semibold">邀请好友</h3>
                    {contacts.isPending && (
                      <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                        <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                        正在加载好友…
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
                    {contacts.isSuccess && availableFriends.length === 0 && (
                      <p className="text-sm text-muted-foreground">暂无可邀请的好友。</p>
                    )}
                    {contacts.isSuccess && availableFriends.length > 0 && (
                      <>
                        <p className="text-xs text-muted-foreground">选择一位好友邀请加入群聊。</p>
                        <FriendPicker
                          contacts={availableFriends}
                          disabledIds={inviteDisabledIds}
                          onSelect={userId => void invite(userId)}
                          heightClass="h-56"
                          ariaLabel="邀请好友"
                        />
                        {busyKey?.startsWith('invite:') && (
                          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                            正在邀请…
                          </p>
                        )}
                      </>
                    )}
                  </section>
                )}
                {active && (
                  <section className="flex flex-col gap-3" aria-labelledby="group-manage-title">
                    <h3 id="group-manage-title" className="text-sm font-semibold">群管理</h3>
                    {viewerRole === 'owner' && (
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <p className="text-sm">
                          全员禁言：{room.mute_all ? '已开启' : '未开启'}
                        </p>
                        <Button
                          type="button"
                          variant={room.mute_all ? 'outline' : 'destructive'}
                          className="h-11"
                          disabled={busyKey !== null || confirmBusy}
                          onClick={() => prepareConfirm({ kind: 'mute-all', value: !room.mute_all })}
                        >
                          {room.mute_all ? '关闭全员禁言' : '开启全员禁言'}
                        </Button>
                      </div>
                    )}
                    <div className="flex flex-wrap gap-2">
                      {viewerRole !== 'owner' && (
                        <Button
                          type="button"
                          variant="outline"
                          className="h-11"
                          disabled={busyKey !== null || confirmBusy}
                          onClick={() => prepareConfirm({ kind: 'exit' })}
                        >
                          退出群聊
                        </Button>
                      )}
                      {viewerRole === 'owner' && (
                        <>
                          <p className="w-full text-xs text-muted-foreground">
                            群主需先转让群主或解散群聊后才能退出。
                          </p>
                          <Button
                            type="button"
                            variant="destructive"
                            className="h-11"
                            disabled={busyKey !== null || confirmBusy}
                            onClick={() => prepareConfirm({ kind: 'disband' })}
                          >
                            解散群聊
                          </Button>
                        </>
                      )}
                    </div>
                  </section>
                )}
              </div>
            </div>
          )}
          <SheetFooter className="shrink-0 border-t p-4">
            <SheetClose asChild>
              <Button type="button" variant="outline" className="h-11 w-full">
                关闭
              </Button>
            </SheetClose>
          </SheetFooter>
        </SheetContent>
      </Sheet>
    </>
  );

  return overlays;
}

function MemberVirtualList({
  items,
  room,
  currentUserId,
  contacts,
  viewerRole,
  busy,
  onOpenProfile,
  onMute,
  onToggleRole,
  onRemove,
  onTransfer,
  onExit,
}: {
  items: RoomMemberView[];
  room: RoomSummary;
  currentUserId: string;
  contacts: ContactView[] | undefined;
  viewerRole: 'owner' | 'admin' | 'member';
  busy: boolean;
  onOpenProfile: (member: RoomMemberView) => void;
  onMute: (member: RoomMemberView) => void;
  onToggleRole: (member: RoomMemberView) => void;
  onRemove: (member: RoomMemberView) => void;
  onTransfer: (member: RoomMemberView) => void;
  onExit: () => void;
}) {
  const parentRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLDivElement>(null);
  // @tanstack/react-virtual exposes imperative measurement APIs; React Compiler skips this hook by design.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 72,
    overscan: 5,
    getItemKey: index => items[index]?.user_id ?? index,
  });
  const totalSize = virtualizer.getTotalSize();
  useLayoutEffect(() => {
    if (canvasRef.current) canvasRef.current.style.height = `${totalSize}px`;
  }, [totalSize]);
  return (
    <div ref={parentRef} className="h-72 min-h-0 overflow-y-auto rounded-md border p-1" role="list" aria-label="群成员">
      <div ref={canvasRef} className="relative w-full">
        {virtualizer.getVirtualItems().map(item => {
          const member = items[item.index];
          if (!member) return null;
          return (
            <MemberListRow
              key={member.user_id}
              start={item.start}
              index={item.index}
              measureElement={virtualizer.measureElement}
            >
              <MemberRow
                member={member}
                room={room}
                currentUserId={currentUserId}
                remark={remarkFor(contacts, member.user_id)}
                viewerRole={viewerRole}
                busy={busy}
                onOpenProfile={onOpenProfile}
                onMute={onMute}
                onToggleRole={onToggleRole}
                onRemove={onRemove}
                onTransfer={onTransfer}
                onExit={onExit}
              />
            </MemberListRow>
          );
        })}
      </div>
    </div>
  );
}
