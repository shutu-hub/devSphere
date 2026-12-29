import { useMemo, useRef, useState } from 'react';
import { ChevronRight, LoaderCircle, MoreHorizontal, Plus, Search, UserMinus, X } from 'lucide-react';
import { ChatApiError } from '../../shared/api/chat';
import type { RoomMemberView, RoomSummary, UserProfile } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Badge } from '../../shared/ui/badge';
import { Button } from '../../shared/ui/button';
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger,
} from '../../shared/ui/dropdown-menu';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { ContactProfilePanel } from '../contacts/contact-profile';
import { FriendPicker } from '../contacts/friend-picker';
import { contactName, remarkFor, sortedContacts } from '../contacts/model';
import { errorText, isMuted } from '../chat/format';
import { normalizeRole } from '../chat/model/rooms';
import { useContacts, useMembers, useProfiles, useRoomInfo } from '../chat/queries';
import { chatSession } from '../chat/session-runtime';
import { UserAvatar } from '@/shared/components/user-avatar';
import { GroupAvatarSection } from './group-avatar-section';
import { PresenceLine } from '../presence/presence-line';
import { usePresenceTargets } from '../presence/presence-runtime';
import { GroupProfileSection } from './group-info-sheet';
import {
  canRemoveGroupMember, groupMemberActionIds,
  type GroupMemberActionId, type GroupViewerRole,
} from './group-member-model';

type ConfirmState =
  | { kind: 'remove'; member: RoomMemberView }
  | { kind: 'exit' }
  | { kind: 'transfer'; member: RoomMemberView }
  | { kind: 'mute-all'; value: boolean }
  | { kind: 'disband' }
  | null;

type ErrorRetry = 'none' | 'group' | 'sync';

type MemberProfileState = 'loading' | 'ready' | 'error';

const QUICK_MEMBER_LIMIT = 24;
const REMOVE_MEMBER_LIMIT = 60;
const SEARCH_RESULT_LIMIT = 60;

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

function profileState(isError: boolean, hasData: boolean): MemberProfileState {
  return isError ? 'error' : hasData ? 'ready' : 'loading';
}

function QuickMemberTile({
  member,
  name,
  profile,
  viewerRole,
  self,
  active,
  muted,
  busy,
  removeMode,
  showDetails,
  onOpenProfile,
  onMute,
  onToggleRole,
  onTransfer,
  onRemove,
  onExit,
}: {
  member: RoomMemberView;
  name: string;
  profile: UserProfile | null;
  viewerRole: GroupViewerRole;
  self: boolean;
  active: boolean;
  muted: boolean;
  busy: boolean;
  removeMode: boolean;
  showDetails: boolean;
  onOpenProfile: (member: RoomMemberView) => void;
  onMute: (member: RoomMemberView) => void;
  onToggleRole: (member: RoomMemberView) => void;
  onTransfer: (member: RoomMemberView) => void;
  onRemove: (member: RoomMemberView) => void;
  onExit: () => void;
}) {
  const targetRole = normalizeRole(member.role);
  const actionIds = groupMemberActionIds(viewerRole, self, targetRole, active);
  const actions: Array<{ id: GroupMemberActionId; label: string; destructive?: boolean; run: () => void }> =
    actionIds.map(id => {
      if (id === 'mute') return { id, label: muted ? '解除禁言' : '禁言 24 小时', run: () => onMute(member) };
      if (id === 'role') return { id, label: targetRole === 'admin' ? '取消管理员' : '设为管理员', run: () => onToggleRole(member) };
      if (id === 'transfer') return { id, label: '转让群主', destructive: true, run: () => onTransfer(member) };
      if (id === 'remove') return { id, label: '移除成员', destructive: true, run: () => onRemove(member) };
      return { id, label: '退出群聊', destructive: true, run: onExit };
    });
  const roleLabel = targetRole === 'owner' ? '群主' : targetRole === 'admin' ? '管理员' : '成员';
  return (
    <li className="flex min-w-0 flex-col items-center gap-1" data-sidebar-member-id={member.user_id}>
      <Button
        type="button"
        variant="ghost"
        className="h-auto min-h-[52px] w-full flex-col gap-1 whitespace-normal p-0 text-xs font-normal"
        data-sidebar-member-profile={member.user_id}
        aria-label={removeMode ? `移除成员：${name}` : `查看${name}的资料`}
        disabled={busy}
        onClick={() => removeMode ? onRemove(member) : onOpenProfile(member)}
      >
        <UserAvatar profile={profile} className="size-[52px] shrink-0" />
        <span className={showDetails || removeMode ? "max-w-full truncate" : "sr-only"}>{name}</span>
      </Button>
      <PresenceLine userId={member.user_id} compact={!showDetails || removeMode} />
      {showDetails && !removeMode && (targetRole !== 'member' || muted) && (
        <div className="flex flex-wrap justify-center gap-1">
          {targetRole !== 'member' && <Badge variant="secondary">{roleLabel}</Badge>}
          {muted && <Badge variant="outline">已禁言</Badge>}
        </div>
      )}
      {showDetails && !removeMode && actions.length > 0 && (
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
    </li>
  );
}

export function GroupInfoSidebar({
  room,
  currentUserId,
  onClose,
}: {
  room: RoomSummary;
  currentUserId: string;
  onClose: () => void;
}) {
  const members = useMembers(room.id, true);
  const infoQuery = useRoomInfo(room.id, true);
  const [search, setSearch] = useState('');
  const [managementOpen, setManagementOpen] = useState(false);
  const searchTerm = search.trim();
  const searchActive = searchTerm.length > 0;
  const [inviteOpen, setInviteOpen] = useState(false);
  const [removeMode, setRemoveMode] = useState(false);
  const contacts = useContacts(inviteOpen || searchActive);
  const [profileUserId, setProfileUserId] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);
  const [confirmError, setConfirmError] = useState('');
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [errorRetry, setErrorRetry] = useState<ErrorRetry>('none');
  const [status, setStatus] = useState('');
  const [loadingAll, setLoadingAll] = useState(false);
  const [searchLoadError, setSearchLoadError] = useState('');
  const [morePending, setMorePending] = useState(false);
  const [moreError, setMoreError] = useState('');
  const [visibleLimit, setVisibleLimit] = useState(QUICK_MEMBER_LIMIT);
  const loadingAllRef = useRef(false);
  const searchActivatedRef = useRef(false);
  const membersHeadingRef = useRef<HTMLHeadingElement>(null);
  const viewerRole = normalizeRole(room.membership.role) as GroupViewerRole;
  const active = room.status === 'active' && room.type === 'group';
  const canEditProfile = active && viewerRole !== 'member';

  const memberItems = useMemo(() => members.data?.items ?? [], [members.data]);
  const memberIdSet = useMemo(() => new Set(memberItems.map(member => member.user_id)), [memberItems]);
  const availableFriends = useMemo(() => sortedContacts(contacts.data ?? []).filter(contact =>
    contact.user_id !== currentUserId && !memberIdSet.has(contact.user_id)), [contacts.data, currentUserId, memberIdSet]);
  const inviteDisabledIds = useMemo(() => {
    if (!busyKey?.startsWith('invite:')) return undefined;
    return new Set(availableFriends.map(contact => contact.user_id));
  }, [availableFriends, busyKey]);

  const profileCandidates = useMemo(() => {
    if (searchActive) return memberItems;
    const limit = removeMode ? Math.max(REMOVE_MEMBER_LIMIT, visibleLimit) : visibleLimit;
    return memberItems.slice(0, limit);
  }, [memberItems, removeMode, searchActive, visibleLimit]);
  const profileIds = useMemo(() => profileCandidates.map(member => member.user_id), [profileCandidates]);
  const profileResults = useProfiles(profileIds);

  const decoratedMembers = useMemo(() => profileCandidates.map((member, index) => {
    const result = profileResults[index];
    const state = profileState(Boolean(result?.isError), Boolean(result?.data));
    const remark = remarkFor(contacts.data, member.user_id);
    const profile = result?.data ?? null;
    const name = member.user_id === currentUserId ? '你' : contactName(profile, remark, state);
    const searchValues = [name, profile?.display_name, profile?.username, remark]
      .filter((value): value is string => Boolean(value))
      .join(' ')
      .toLowerCase();
    return { member, name, profile, state, searchValues };
  }), [contacts.data, currentUserId, profileCandidates, profileResults]);

  const term = searchTerm.toLowerCase();
  const matchingMembers = searchActive
    ? decoratedMembers.filter(item => item.searchValues.includes(term))
    : decoratedMembers;
  const removableMembers = removeMode
    ? matchingMembers.filter(item => canRemoveGroupMember(
      viewerRole,
      item.member.user_id === currentUserId,
      normalizeRole(item.member.role) as GroupViewerRole,
      active,
    ))
    : matchingMembers;
  const displayedMembers = (searchActive || removeMode)
    ? removableMembers.slice(0, SEARCH_RESULT_LIMIT)
    : decoratedMembers.slice(0, visibleLimit);
  const displayedMemberIds = useMemo(() => displayedMembers.map(item => item.member.user_id), [displayedMembers]);
  usePresenceTargets(displayedMemberIds);
  const profilesPending = profileResults.some(result => result.isPending);
  const profileErrors = profileResults.some(result => result.isError);
  const totalMemberCount = infoQuery.data?.memberCount;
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
        ? document.querySelector<HTMLButtonElement>(`[data-sidebar-member-profile="${targetId}"]`)
        : null;
      if (target) target.focus();
      else membersHeadingRef.current?.focus();
    });
  }

  async function loadAllForSearch() {
    if (loadingAllRef.current) return;
    loadingAllRef.current = true;
    setLoadingAll(true);
    setSearchLoadError('');
    try {
      const refreshed = await members.refetch();
      if (refreshed.error) throw refreshed.error;
      let current = await chatSession.loadMoreMembers(room.id);
      while (current.hasMore) current = await chatSession.loadMoreMembers(room.id);
    } catch (caught) {
      setSearchLoadError(errorText(caught, OVERRIDES));
      if (caught instanceof ChatApiError && (caught.status === 403 || caught.status === 409)) {
        void refreshGroup();
      }
    } finally {
      loadingAllRef.current = false;
      setLoadingAll(false);
    }
  }

  async function loadMoreMembers() {
    if (morePending) return;
    setMorePending(true);
    setMoreError('');
    try {
      if (memberItems.length <= visibleLimit && members.data?.hasMore) {
        await chatSession.loadMoreMembers(room.id);
      }
      setVisibleLimit(current => current + QUICK_MEMBER_LIMIT);
    } catch (caught) {
      setMoreError(errorText(caught, OVERRIDES));
      if (caught instanceof ChatApiError && (caught.status === 403 || caught.status === 409)) {
        void refreshGroup();
      }
    } finally {
      setMorePending(false);
    }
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

  const membersLoadingStatus = loadingAll
    ? `正在加载全部成员（已加载 ${memberItems.length}${totalMemberCount !== undefined ? ` / ${totalMemberCount}` : ''}）…`
    : null;
  const hasMoreMembers = Boolean(members.data?.hasMore);
  const searchStillLoading = searchActive && !searchLoadError && (loadingAll || hasMoreMembers);
  const noSearchMatches = searchActive
    && !searchStillLoading
    && !profilesPending
    && removableMembers.length === 0;
  const noRemoveCandidates = removeMode
    && !searchActive
    && displayedMembers.length === 0
    && !members.isPending;
  const shownCount = displayedMembers.length;
  const matchedCount = removableMembers.length;
  const canLoadMore = !searchActive && !removeMode
    && (Boolean(members.data?.hasMore) || memberItems.length > visibleLimit);

  return (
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
      <aside
        className="flex min-h-0 w-(--group-information-width) shrink-0 flex-col border-l bg-background"
        aria-label="群信息侧栏"
      >
        <div data-workspace-heading="group" className="flex h-(--workspace-heading-height) shrink-0 items-center justify-between border-b px-6 min-[92.5rem]:h-[88px]">
          <h2 className="text-xl font-semibold min-[92.5rem]:text-[26px]">群信息</h2>
          <Button variant="ghost" size="icon" aria-label="关闭群信息" className="size-11 text-muted-foreground [&_svg]:size-5 min-[92.5rem]:[&_svg]:size-6" onClick={onClose}>
            <X aria-hidden="true" />
          </Button>
        </div>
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
          <div className="min-h-0 flex-1 overflow-y-auto">
            <div className="flex flex-col px-6">
              {(error || status) && (
                <div className="flex flex-col gap-2">
                  {error && (
                    <Alert variant="destructive" role="alert">
                      <AlertTitle>群操作失败</AlertTitle>
                      <AlertDescription className="flex flex-col items-start gap-2">
                        {error}
                        {errorRetry === 'group' && (
                          <Button type="button" variant="outline" className="h-11" onClick={() => { setError(''); setErrorRetry('none'); void refreshGroup(); }}>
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
              <section className="flex flex-col gap-3 border-b py-5 min-[92.5rem]:py-6" aria-labelledby="sidebar-members-title">
                <div className="flex items-center justify-between gap-2">
                  <h3
                    id="sidebar-members-title"
                    ref={membersHeadingRef}
                    tabIndex={-1}
                    className="text-base font-semibold outline-none min-[92.5rem]:text-xl"
                  >
                    群成员
                  </h3>
                  <span className="sr-only">
                    {totalMemberCount !== undefined
                      ? `${totalMemberCount} 位成员`
                      : members.isPending ? '加载中…' : ''}
                  </span>
                </div>
                <div className="relative">
                  <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground min-[92.5rem]:left-4 min-[92.5rem]:size-5" aria-hidden="true" />
                  <Label htmlFor="sidebar-member-search" className="sr-only">搜索群成员</Label>
                  <Input
                    id="sidebar-member-search"
                    type="search"
                    className="h-11 rounded-lg bg-background pl-9 min-[92.5rem]:h-[50px] min-[92.5rem]:rounded-[14px] min-[92.5rem]:pl-12 min-[92.5rem]:text-base"
                    placeholder="搜索成员"
                    value={search}
                    onChange={event => {
                      const value = event.target.value;
                      setSearch(value);
                      const active = value.trim().length > 0;
                      if (active && !searchActivatedRef.current) void loadAllForSearch();
                      searchActivatedRef.current = active;
                    }}
                    aria-describedby="sidebar-member-search-help"
                  />
                  <p id="sidebar-member-search-help" className="sr-only">
                    {searchActive
                      ? '按成员名称搜索当前群的真实成员。'
                      : hasMoreMembers
                        ? '已加载部分成员；输入姓名搜索全部群成员。'
                        : '搜索当前群的真实成员。'}
                  </p>
                </div>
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
                {members.isPending && (
                  <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                    <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                    正在加载成员…
                  </p>
                )}
                {searchLoadError && (
                  <Alert variant="destructive" role="alert">
                    <AlertTitle>无法加载全部成员</AlertTitle>
                    <AlertDescription className="flex flex-col items-start gap-2">
                      {searchLoadError}
                      <Button type="button" variant="outline" className="h-11" onClick={() => void loadAllForSearch()}>
                        重试加载
                      </Button>
                    </AlertDescription>
                  </Alert>
                )}
                {!members.isPending && !members.isError && (
                  <>
                    {searchStillLoading && (
                      <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                        <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                        {membersLoadingStatus ?? '正在加载全部成员…'}
                      </p>
                    )}
                    {!searchStillLoading && profilesPending && searchActive && (
                      <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                        <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                        正在加载成员资料…
                      </p>
                    )}
                    {profileErrors && searchActive && (
                      <p className="text-xs text-muted-foreground" role="status">
                        部分成员资料暂不可用，搜索结果可能不完整。
                      </p>
                    )}
                    {searchActive && !searchStillLoading && !profilesPending && !noSearchMatches && matchedCount > shownCount && (
                      <p className="text-xs text-muted-foreground" role="status">
                        匹配 {matchedCount} 人，仅显示前 {shownCount} 人；请输入更精确的关键词。
                      </p>
                    )}
                    {removeMode && !searchActive && !noRemoveCandidates && matchedCount > shownCount && (
                      <p className="text-xs text-muted-foreground" role="status">
                        可移出 {matchedCount} 人，仅显示前 {shownCount} 人；输入姓名可搜索其他成员。
                      </p>
                    )}
                    {searchActive && !searchStillLoading && !profilesPending && noSearchMatches && !removeMode && (
                      <p className="text-sm text-muted-foreground">没有找到匹配的成员。</p>
                    )}
                    {searchActive && !searchStillLoading && !profilesPending && noSearchMatches && removeMode && (
                      <p className="text-sm text-muted-foreground">没有找到可移出的匹配成员。</p>
                    )}
                    {noRemoveCandidates && (
                      <p className="text-sm text-muted-foreground">
                        当前没有可移出的成员。{hasMoreMembers ? '请搜索其他成员。' : ''}
                      </p>
                    )}
                    {members.data && memberItems.length === 0 && !searchActive && (
                      <p className="text-sm text-muted-foreground">暂无成员。</p>
                    )}
                    <ul
                      id="sidebar-member-grid"
                      role="list"
                      className="mt-3 grid grid-cols-4 gap-1 xl:grid-cols-5 xl:gap-2"
                      aria-label={removeMode ? '可移出的群成员' : '群成员头像网格'}
                    >
                      {displayedMembers.map(item => (
                        <QuickMemberTile
                          key={item.member.user_id}
                          member={item.member}
                          name={item.name}
                          profile={item.profile}
                          viewerRole={viewerRole}
                          self={item.member.user_id === currentUserId}
                          active={active}
                          muted={isMuted(item.member.muted_until)}
                          busy={busyKey !== null || confirmBusy}
                          removeMode={removeMode}
                          showDetails={managementOpen || searchActive}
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
                          onTransfer={member => prepareConfirm({ kind: 'transfer', member })}
                          onRemove={member => prepareConfirm({ kind: 'remove', member })}
                          onExit={() => prepareConfirm({ kind: 'exit' })}
                        />
                      ))}
                      {!removeMode && active && (
                        <li>
                          <Button
                            type="button"
                            variant="secondary"
                            size="icon"
                            className="size-[52px] rounded-full bg-accent shadow-none [&_svg]:size-6"
                            aria-label="添加"
                            aria-expanded={inviteOpen}
                            aria-controls={inviteOpen ? 'sidebar-invite-panel' : undefined}
                            onClick={() => {
                              setInviteOpen(current => !current);
                              setRemoveMode(false);
                            }}
                          >
                            <Plus aria-hidden="true" />
                          </Button>
                        </li>
                      )}
                      {active && (managementOpen || removeMode) && (
                        <li>
                          <Button
                            type="button"
                            variant="outline"
                            className="h-auto min-h-11 w-full flex-col gap-1 whitespace-normal p-2 text-xs font-normal"
                            aria-pressed={removeMode}
                            aria-controls="sidebar-member-grid"
                            disabled={viewerRole === 'member' || busyKey !== null || confirmBusy}
                            onClick={() => {
                              setRemoveMode(current => !current);
                              setInviteOpen(false);
                            }}
                          >
                            <UserMinus aria-hidden="true" />
                            移出
                          </Button>
                        </li>
                      )}
                    </ul>
                    {canLoadMore && (
                      <div className="flex flex-col gap-2">
                        {moreError && (
                          <Alert variant="destructive" role="alert">
                            <AlertTitle>无法加载更多成员</AlertTitle>
                            <AlertDescription className="flex flex-col items-start gap-2">
                              {moreError}
                              <Button type="button" variant="outline" className="h-11" onClick={() => void loadMoreMembers()}>
                                重试
                              </Button>
                            </AlertDescription>
                          </Alert>
                        )}
                        <Button
                          type="button"
                          variant="outline"
                          className="h-11"
                          disabled={morePending}
                          aria-busy={morePending}
                          onClick={() => void loadMoreMembers()}
                        >
                          {morePending ? '加载中…' : members.data?.hasMore ? '加载更多成员' : '显示更多成员'}
                        </Button>
                      </div>
                    )}
                    {hasMoreMembers && !searchActive && (
                      <p className="text-xs text-muted-foreground">
                        已加载 {memberItems.length} 位{memberItems.length > shownCount ? `，显示前 ${shownCount} 位` : ''}
                        {totalMemberCount !== undefined ? ` / 共 ${totalMemberCount} 位` : ''}；输入姓名可搜索全部成员。
                      </p>
                    )}
                    {managementOpen && !hasMoreMembers && memberItems.length > 0 && !searchActive && (
                      <p className="text-xs text-muted-foreground">
                        共 {memberItems.length} 位成员。
                      </p>
                    )}
                  </>
                )}
              </section>
              {inviteOpen && active && (
                <section
                  id="sidebar-invite-panel"
                  className="flex flex-col gap-3 rounded-md border p-3"
                  aria-labelledby="sidebar-invite-title"
                >
                  <div className="flex items-center justify-between gap-2">
                    <h4 id="sidebar-invite-title" className="text-sm font-semibold">邀请好友</h4>
                    <Button type="button" variant="ghost" className="h-11" onClick={() => setInviteOpen(false)}>
                      收起
                    </Button>
                  </div>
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
              {!managementOpen && (
                <section className="border-b py-4 min-[92.5rem]:min-h-[136px] min-[92.5rem]:py-5" aria-labelledby="sidebar-announcement-title">
                  <h3 id="sidebar-announcement-title" className="mb-2 text-base font-semibold min-[92.5rem]:mb-3 min-[92.5rem]:text-xl">群公告</h3>
                  <p className="whitespace-pre-wrap wrap-break-word text-sm min-[92.5rem]:text-lg">
                    {infoQuery.isError ? '群公告暂不可用' : infoQuery.isPending ? '正在加载…' : infoQuery.data?.announcement || '暂无公告'}
                  </p>
                  {infoQuery.isError && <Button variant="ghost" onClick={() => void infoQuery.refetch()}>重试</Button>}
                </section>
              )}
              <Button
                variant="ghost"
                aria-expanded={managementOpen}
                className="min-h-12 justify-between rounded-none border-b px-0 text-base font-medium [&_svg]:size-4 min-[92.5rem]:min-h-[75px] min-[92.5rem]:text-xl min-[92.5rem]:[&_svg]:size-5"
                onClick={() => {
                  setManagementOpen(open => !open);
                  setRemoveMode(false);
                }}
              >
                群管理
                <ChevronRight className={managementOpen ? 'rotate-90' : undefined} aria-hidden="true" />
              </Button>
              {managementOpen && <div className="flex flex-col gap-4 pt-4 pb-6">
              <GroupProfileSection
                room={room}
                canEdit={canEditProfile}
                idPrefix="sidebar-"
                onStatus={message => showStatus(message)}
                onError={(message, retry) => {
                  if (message) showError(message, retry);
                  else { setError(''); setErrorRetry('none'); }
                }}
              />
              <GroupAvatarSection
                room={room}
                canEdit={canEditProfile}
                idPrefix="sidebar-"
                onRefresh={refreshGroup}
              />
              {active && (
                <section className="flex flex-col gap-3" aria-labelledby="sidebar-group-manage-title">
                  <h3 id="sidebar-group-manage-title" className="sr-only">群管理操作</h3>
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
              </div>}
            </div>
          </div>
        )}
      </aside>
    </>
  );
}
