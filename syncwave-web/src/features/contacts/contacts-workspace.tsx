import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ContactRound, ListChecks, LoaderCircle, Search, ShieldBan, UserPlus, Users } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import type { ContactView } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Badge } from '../../shared/ui/badge';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { Input } from '../../shared/ui/input';
import { cn } from '../../shared/lib/utils';
import { useChatStore } from '../chat/chat-store';
import { ConnectionStatus } from '../chat/connection-status';
import { errorText } from '../chat/format';
import { useBlocks, useContacts, useFriendRequests, useProfile, useProfiles } from '../chat/queries';
import { UserAvatar } from '@/shared/components/user-avatar';
import { AddFriendPanel } from './add-friend-panel';
import { BatchRemarkDialog, BATCH_CONTACT_REMARK_GUARD_KEY } from './batch-remark-dialog';
import { BlocksPanel } from './blocks-panel';
import { ContactProfilePanel } from './contact-profile';
import { NewFriendsPanel } from './new-friends-panel';
import { contactName, incomingRequestCount, sortedContacts } from './model';

type Panel =
  | { kind: 'none' }
  | { kind: 'new-friends' }
  | { kind: 'add-friend' }
  | { kind: 'blocks' }
  | { kind: 'profile'; userId: string };

function ContactRow({
  contact,
  selected,
  onSelect,
  start,
  index,
  measureElement,
}: {
  contact: ContactView;
  selected: boolean;
  onSelect: () => void;
  start: number;
  index: number;
  measureElement: (element: HTMLDivElement | null) => void;
}) {
  const profile = useProfile(contact.user_id);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = contactName(profile.data, contact.remark, state);
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    element.style.transform = `translateY(${start}px)`;
    measureElement(element);
  }, [measureElement, start]);
  return (
    <div ref={ref} data-index={index} className="absolute top-0 left-0 w-full">
      <Button
        type="button"
        variant="ghost"
        aria-current={selected ? 'true' : undefined}
        className="h-[76px] w-full justify-start gap-4 rounded-xl border border-transparent px-3 text-left hover:border-border hover:bg-transparent aria-[current=true]:border-foreground/20"
        data-contact-id={contact.user_id}
        onClick={onSelect}
      >
        <UserAvatar profile={profile.data ?? null} className="size-11 shrink-0 sm:size-12" />
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-base font-semibold">{name}</span>
          <span className="truncate text-sm text-muted-foreground">
            {profile.data ? profile.data.bio || `@${profile.data.username}` : state === 'error' ? '资料暂不可用' : '加载中…'}
          </span>
        </span>
      </Button>
    </div>
  );
}

function ContactList({
  contacts,
  selectedUserId,
  onSelect,
}: {
  contacts: ContactView[];
  selectedUserId: string | null;
  onSelect: (userId: string) => void;
}) {
  const parentRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLDivElement>(null);
  // @tanstack/react-virtual exposes imperative measurement APIs; React Compiler skips this hook by design.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: contacts.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 76,
    overscan: 8,
    getItemKey: index => contacts[index]?.user_id ?? index,
  });
  const totalSize = virtualizer.getTotalSize();
  useLayoutEffect(() => {
    if (canvasRef.current) canvasRef.current.style.height = `${totalSize}px`;
  }, [totalSize]);
  return (
    <div ref={parentRef} className="min-h-0 flex-1 overflow-y-auto px-2 sm:px-3" role="list" aria-label="好友列表">
      <div ref={canvasRef} className="relative w-full max-w-2xl">
        {virtualizer.getVirtualItems().map(item => {
          const contact = contacts[item.index];
          if (!contact) return null;
          return (
            <ContactRow
              key={contact.user_id}
              contact={contact}
              selected={selectedUserId === contact.user_id}
              start={item.start}
              index={item.index}
              measureElement={virtualizer.measureElement}
              onSelect={() => onSelect(contact.user_id)}
            />
          );
        })}
      </div>
    </div>
  );
}

const CONTACT_SEARCH_BATCH = 32;
const categoryButtonClass = 'h-11 justify-start rounded-xl border border-transparent hover:border-border hover:bg-transparent aria-[current=page]:border-foreground/20';

export function ContactsWorkspace({ user }: { user: AuthUser }) {
  const contacts = useContacts();
  const requests = useFriendRequests();
  const blocks = useBlocks();
  const guards = useChatStore(state => state.guards);
  const rebuilding = useChatStore(state => state.syncRebuilding);
  const [panel, setPanel] = useState<Panel>({ kind: 'none' });
  const [batchOpen, setBatchOpen] = useState(false);
  const [batchSession, setBatchSession] = useState(0);
  const [search, setSearch] = useState('');
  const [searchLimit, setSearchLimit] = useState(CONTACT_SEARCH_BATCH);
  const orderedContacts = useMemo(() => sortedContacts(contacts.data ?? []), [contacts.data]);
  const keyword = search.trim().toLocaleLowerCase();
  const searchScope = keyword ? orderedContacts.slice(0, searchLimit) : [];
  const profiles = useProfiles(searchScope.map(contact => contact.user_id));
  const readingProfiles = profiles.some(profile => profile.isPending);
  const failedProfiles = profiles.filter(profile => profile.isError);
  const hasMore = Boolean(keyword) && searchScope.length < orderedContacts.length;
  const visibleContacts = keyword
    ? searchScope.filter((contact, index) => {
      const profile = profiles[index]?.data;
      return [contact.remark, profile?.display_name, profile?.username].some(
        value => value?.toLocaleLowerCase().includes(keyword),
      );
    })
    : orderedContacts;
  const activeGuards = Object.values(guards);
  // A failed batch-remark guard is itself a reason to reopen the dialog and
  // retry its sync; other contact guards wait for their own action surface.
  const blockingContactGuards = activeGuards.some(guard =>
    guard.segments.includes('contacts') && guard.key !== BATCH_CONTACT_REMARK_GUARD_KEY);
  const batchDisabled = !contacts.isSuccess || rebuilding || orderedContacts.length === 0 || blockingContactGuards;
  const contactsConfirmed = contacts.isSuccess && !rebuilding &&
    !activeGuards.some(guard => guard.segments.includes('contacts'));
  const requestsConfirmed = requests.isSuccess && !rebuilding &&
    !activeGuards.some(guard => guard.segments.includes('friend_requests') || guard.segments.includes('contacts'));
  const blocksConfirmed = blocks.isSuccess && !rebuilding &&
    !activeGuards.some(guard => guard.segments.includes('blocks'));
  const pendingCount = requestsConfirmed ? incomingRequestCount(requests.data, user.id) : null;
  const showFriends = panel.kind === 'none';
  const selectedUserId = panel.kind === 'profile' ? panel.userId : null;
  const headingRef = useRef<HTMLHeadingElement>(null);
  const batchButtonRef = useRef<HTMLButtonElement>(null);

  function backToContacts() {
    setPanel({ kind: 'none' });
    requestAnimationFrame(() => headingRef.current?.focus());
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col sm:flex-row">
      <aside
        className={cn('shrink-0 flex-col bg-background sm:flex sm:w-[clamp(220px,23vw,274px)] sm:border-r', showFriends ? 'flex' : 'hidden')}
        aria-labelledby="contacts-title"
      >
        <div className="flex h-[72px] shrink-0 items-center justify-between gap-2 px-4 sm:px-5 min-[92.5rem]:h-[88px]">
          <h1 id="contacts-title" ref={headingRef} tabIndex={-1} className="text-xl font-semibold focus-visible:outline-ring">联系人</h1>
          <div className="flex items-center gap-0.5">
            <Button
              variant="ghost"
              size="icon"
              aria-label="添加朋友"
              className="[&_svg]:size-5"
              onClick={() => setPanel({ kind: 'add-friend' })}
            >
              <UserPlus aria-hidden="true" />
            </Button>
            <Button
              ref={batchButtonRef}
              variant="ghost"
              size="icon"
              aria-label="批量备注"
              className="[&_svg]:size-5"
              disabled={batchDisabled}
              onClick={() => {
                setBatchSession(session => session + 1);
                setBatchOpen(true);
              }}
            >
              <ListChecks aria-hidden="true" />
            </Button>
          </div>
        </div>
        <div className="flex flex-col gap-2 px-4 pb-1 sm:px-5">
          <div className="relative">
            <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
            <Input
              type="search"
              aria-label="搜索联系人"
              placeholder="搜索联系人"
              className="h-11 rounded-xl bg-transparent pl-9 shadow-none"
              value={search}
              onChange={event => {
                setSearch(event.target.value);
                setSearchLimit(CONTACT_SEARCH_BATCH);
                setPanel({ kind: 'none' });
              }}
            />
          </div>
          <ConnectionStatus />
        </div>
        <div className="flex shrink-0 flex-col gap-1 px-3 py-3">
          <Button
            variant="ghost"
            className={categoryButtonClass}
            aria-current={showFriends || selectedUserId ? 'page' : undefined}
            onClick={backToContacts}
          >
            <ContactRound aria-hidden="true" />
            <span className="min-w-0 flex-1 text-left">我的好友</span>
            {contactsConfirmed && <span className="text-muted-foreground">{orderedContacts.length}</span>}
          </Button>
          <Button
            variant="ghost"
            className={categoryButtonClass}
            aria-current={panel.kind === 'new-friends' ? 'page' : undefined}
            aria-label={pendingCount ? '新的朋友，' + pendingCount + ' 条待处理申请' : '新的朋友'}
            onClick={() => setPanel({ kind: 'new-friends' })}
          >
            <Users aria-hidden="true" />
            <span className="min-w-0 flex-1 text-left">新的朋友</span>
            {!!pendingCount && <Badge variant="destructive" aria-hidden="true">{pendingCount}</Badge>}
          </Button>
          <Button
            variant="ghost"
            className={categoryButtonClass}
            aria-current={panel.kind === 'blocks' ? 'page' : undefined}
            aria-label="黑名单"
            onClick={() => setPanel({ kind: 'blocks' })}
          >
            <ShieldBan aria-hidden="true" />
            <span className="min-w-0 flex-1 text-left">黑名单</span>
            {blocksConfirmed && <span className="text-muted-foreground">{blocks.data.length}</span>}
          </Button>
        </div>
      </aside>
      <main className="flex min-h-0 min-w-0 flex-1">
        {panel.kind === 'new-friends' && <NewFriendsPanel selfId={user.id} onBack={backToContacts} />}
        {panel.kind === 'add-friend' && <AddFriendPanel currentUserId={user.id} onBack={backToContacts} />}
        {panel.kind === 'blocks' && <BlocksPanel onBack={backToContacts} />}
        {(showFriends || selectedUserId) && (
          <div className={cn(
            'relative flex min-h-0 min-w-0 flex-1 flex-col py-2 sm:py-4',
            selectedUserId && 'hidden border-r min-[90rem]:flex min-[90rem]:max-w-[380px] min-[90rem]:basis-[38%]',
          )}>
            <h2 className="sr-only">我的好友</h2>
            {(rebuilding || contacts.isPending) && (
              <p className="flex items-center gap-2 p-4 text-sm text-muted-foreground" role="status">
                <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                {rebuilding ? '正在重新同步…' : '正在加载通讯录…'}
              </p>
            )}
            {contacts.isError && (
              <div className="p-4">
                <Alert variant="destructive" role="alert">
                  <AlertTitle>无法加载通讯录</AlertTitle>
                  <AlertDescription className="flex flex-col items-start gap-2">
                    {errorText(contacts.error)}
                    <Button variant="outline" onClick={() => void contacts.refetch()}>重试</Button>
                  </AlertDescription>
                </Alert>
              </div>
            )}
            {keyword && (readingProfiles || failedProfiles.length > 0 || hasMore) && (
              <div className="flex flex-wrap items-center gap-2 px-4 py-1 text-sm text-muted-foreground" role="status">
                <span>
                  {readingProfiles ? '正在搜索联系人…' : '已搜索 ' + (searchScope.length - failedProfiles.length) + ' / ' + orderedContacts.length + ' 位好友'}
                </span>
                {failedProfiles.length > 0 && (
                  <Button variant="outline" onClick={() => failedProfiles.forEach(profile => void profile.refetch())}>重试资料</Button>
                )}
                {hasMore && (
                  <Button variant="ghost" disabled={readingProfiles} onClick={() => setSearchLimit(limit => limit + CONTACT_SEARCH_BATCH)}>继续搜索</Button>
                )}
              </div>
            )}
            {contactsConfirmed && visibleContacts.length === 0 && !readingProfiles && !hasMore && failedProfiles.length === 0 && (
              <Empty className="flex-1">
                <EmptyHeader>
                  <EmptyMedia variant="icon"><ContactRound aria-hidden="true" /></EmptyMedia>
                  <EmptyTitle>{keyword ? '没有匹配的联系人' : '暂无好友'}</EmptyTitle>
                </EmptyHeader>
                {!keyword && (
                  <EmptyContent>
                    <Button variant="outline" onClick={() => setPanel({ kind: 'add-friend' })}>添加朋友</Button>
                  </EmptyContent>
                )}
              </Empty>
            )}
            {visibleContacts.length > 0 && (
              <ContactList
                key={keyword}
                contacts={visibleContacts}
                selectedUserId={selectedUserId}
                onSelect={userId => setPanel({ kind: 'profile', userId })}
              />
            )}
          </div>
        )}
        {selectedUserId && (
          <ContactProfilePanel key={selectedUserId} userId={selectedUserId} selfId={user.id} backMode="always" onBack={backToContacts} />
        )}
      </main>
      <BatchRemarkDialog
        key={batchSession}
        open={batchOpen}
        onOpenChange={setBatchOpen}
        contacts={orderedContacts}
        onReturnFocus={() => batchButtonRef.current?.focus()}
      />
    </div>
  );
}
