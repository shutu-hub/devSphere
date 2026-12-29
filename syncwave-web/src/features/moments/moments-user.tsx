import { useContacts, useProfile } from '../chat/queries';
import { contactName, remarkFor } from '../contacts/model';
import { UserAvatar } from '@/shared/components/user-avatar';

export function useMomentUserName(userId: string): string {
  const profile = useProfile(userId);
  const contacts = useContacts();
  const remark = remarkFor(contacts.data, userId);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  return contactName(profile.data, remark, state);
}

export function MomentUserName({ userId }: { userId: string }) {
  return <span className="font-medium">{useMomentUserName(userId)}</span>;
}

export function MomentUserAvatar({
  userId,
  className,
}: {
  userId: string;
  className?: string;
}) {
  const profile = useProfile(userId);
  return <UserAvatar profile={profile.data ?? null} className={className} />;
}
