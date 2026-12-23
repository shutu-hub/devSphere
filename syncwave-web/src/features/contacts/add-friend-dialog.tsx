import { LoaderCircle } from 'lucide-react';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import { Button } from '../../shared/ui/button';
import { useProfile } from '../chat/queries';
import { AddFriendAction } from './add-friend-action';
import { ProfileCard } from './profile-card';

export function AddFriendDialog({
  open,
  onOpenChange,
  targetId,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  targetId: string | null;
}) {
  const profile = useProfile(open && targetId ? targetId : '');
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-md" closeLabel="关闭添加朋友">
        <DialogHeader>
          <DialogTitle>添加朋友</DialogTitle>
          <DialogDescription className="sr-only">向该用户发送好友申请</DialogDescription>
        </DialogHeader>
        {!targetId ? (
          <p className="text-sm text-muted-foreground">未选择用户。</p>
        ) : (
          <>
            {profile.isPending ? (
              <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                正在加载资料…
              </p>
            ) : (
              <ProfileCard
                profile={profile.data ?? null}
                state={state}
                onRetry={() => void profile.refetch()}
              />
            )}
            <AddFriendAction targetId={targetId} profile={profile.data ?? null} />
          </>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" className="h-11" onClick={() => onOpenChange(false)}>
            关闭
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
