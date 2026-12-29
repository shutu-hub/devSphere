import { useQuery } from '@tanstack/react-query';
import type { RoomSummary } from '../../shared/api/chat-types';
import { cn } from '../../shared/lib/utils';
import { useContacts, useProfile } from './queries';
import { chatKeys } from './query-keys';
import { chatSession } from './session-runtime';
import { remarkFor } from '../contacts/model';

const memberQueryOptions = {
  retry: false,
  staleTime: Infinity,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;

export function useDirectPeer(room: RoomSummary, currentUserId: string) {
  const needsMemberLookup = room.type === 'direct' && room.created_by === currentUserId;
  const members = useQuery({
    queryKey: chatKeys.members(room.id),
    queryFn: () => chatSession.loadMembers(room.id),
    enabled: needsMemberLookup,
    ...memberQueryOptions,
  });
  const peerId = room.type !== 'direct'
    ? ''
    : room.created_by !== currentUserId
      ? room.created_by
      : members.data?.items.find(member => member.user_id !== currentUserId)?.user_id ?? '';
  const profile = useProfile(peerId);
  return {
    peerId,
    profile,
    membersPending: needsMemberLookup && members.isPending,
    membersError: needsMemberLookup && members.isError,
    refetchMembers: members.refetch,
  };
}

export function RoomTitle({ room, currentUserId, className, id }: {
  room: RoomSummary;
  currentUserId: string;
  className?: string;
  id?: string;
}) {
  const direct = useDirectPeer(room, currentUserId);
  const contacts = useContacts(room.type === 'direct');
  const name = room.type === 'group'
    ? room.name || '群聊'
    : remarkFor(contacts.data, direct.peerId) ||
      direct.profile.data?.display_name || direct.profile.data?.username || '私聊';
  return <span id={id} className={cn('truncate', className)}>{name}</span>;
}
