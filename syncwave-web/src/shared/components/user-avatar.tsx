import type { UserProfile } from '../api/chat-types';
import { Avatar, AvatarFallback, AvatarImage } from '../ui/avatar';
import penguinAvatar from '../../../assets/preview-avatars/penguin.jpg';
import portraitAvatar from '../../../assets/preview-avatars/portrait.jpg';
import sunsetAvatar from '../../../assets/preview-avatars/sunset.jpg';

const previewAvatars = new Map([
  ['syncwave-preview://avatar/penguin', penguinAvatar],
  ['syncwave-preview://avatar/portrait', portraitAvatar],
  ['syncwave-preview://avatar/sunset', sunsetAvatar],
]);

export function UserAvatar({ profile, className }: { profile?: UserProfile | null; className?: string }) {
  const avatar = previewAvatars.get(profile?.avatar_url ?? '');
  const initial = (profile?.display_name || profile?.username || '?').slice(0, 1).toUpperCase();
  return (
    <Avatar className={className} aria-label={profile ? `${profile.display_name || profile.username}的头像` : '用户头像'}>
      {avatar && <AvatarImage src={avatar} alt="" />}
      <AvatarFallback>{initial}</AvatarFallback>
    </Avatar>
  );
}
