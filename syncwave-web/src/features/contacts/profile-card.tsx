import type { ReactNode } from 'react';
import type { UserProfile } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { UserAvatar } from '@/shared/components/user-avatar';
import { contactName, type ProfileState } from './model';

export function ProfileCard({
  profile,
  remark,
  state,
  onRetry,
  presence,
}: {
  profile: UserProfile | null | undefined;
  remark?: string | null;
  state: ProfileState;
  onRetry?: () => void;
  presence?: ReactNode;
}) {
  const name = contactName(profile, remark ?? null, state);
  return (
    <div className="flex flex-col gap-3 rounded-xl border bg-muted/45 p-4">
      <div className="flex items-start gap-4">
        <UserAvatar profile={profile ?? null} className="size-14 shrink-0" />
        <div className="min-w-0 flex-1">
          <h2 className="text-lg font-semibold wrap-break-word">{name}</h2>
          {profile && <p className="text-sm text-muted-foreground wrap-break-word">@{profile.username}</p>}
          {presence && <div className="mt-1.5">{presence}</div>}
          {profile?.bio && <p className="mt-2 text-sm/6 wrap-break-word whitespace-pre-wrap">{profile.bio}</p>}
        </div>
      </div>
      {state === 'error' && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>资料暂不可用</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            无法读取该用户的公开资料。
            {onRetry && (
              <Button type="button" variant="outline" className="h-11" onClick={onRetry}>
                重试
              </Button>
            )}
          </AlertDescription>
        </Alert>
      )}
    </div>
  );
}
