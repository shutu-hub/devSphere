import type { RoomSummary } from '../../shared/api/chat-types';
import { Avatar, AvatarFallback, AvatarImage } from '../../shared/ui/avatar';
import { cn } from '../../shared/lib/utils';
import { useFileImage } from './use-file-image';

export function RoomAvatar({
  room,
  className,
  imageClassName,
}: {
  room: RoomSummary;
  className?: string;
  imageClassName?: string;
}) {
  const isGroup = room.type === 'group';
  const image = useFileImage({
    fileId: isGroup ? room.avatar_file_id : null,
    context: { kind: 'room_avatar', roomId: room.id },
    variant: 'original',
    enabled: isGroup && Boolean(room.avatar_file_id),
  });
  const name = room.name || '群聊';
  const initial = Array.from(name.trim())[0]?.toUpperCase() || '群';
  const unavailable = image.status === 'error';
  return (
    <Avatar
      className={cn('size-8', className)}
      aria-label={`${name}的群头像${unavailable ? '（不可用）' : ''}`}
    >
      {image.status === 'ready' && (
        <AvatarImage
          src={image.url}
          alt={`${name}的群头像`}
          className={cn('object-cover', imageClassName)}
        />
      )}
      <AvatarFallback>
        <span aria-hidden="true" className="text-xs">{initial}</span>
      </AvatarFallback>
    </Avatar>
  );
}
