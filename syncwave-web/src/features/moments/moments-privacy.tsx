import { useState } from 'react';
import { LoaderCircle } from 'lucide-react';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '../../shared/ui/dialog';
import { useMomentsPrivacy, useSetPrivacy } from './queries';
import { momentsErrorText } from './format';

type PrivacyFlags = { hide_their_moments: boolean; hide_my_moments: boolean };

export function MomentsPrivacyDialog({
  targetUserId,
  open,
  onOpenChange,
  onCloseAutoFocus,
}: {
  targetUserId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCloseAutoFocus: (event: Event) => void;
}) {
  const privacy = useMomentsPrivacy(targetUserId, open);
  const setPrivacy = useSetPrivacy(targetUserId);
  const [desired, setDesired] = useState<PrivacyFlags | null>(null);
  const current = desired ?? privacy.data;
  const pending = setPrivacy.isPending;

  function toggle(field: keyof PrivacyFlags) {
    if (!current || pending) return;
    const next: PrivacyFlags = {
      hide_their_moments: current.hide_their_moments,
      hide_my_moments: current.hide_my_moments,
      [field]: !current[field],
    };
    setDesired(next);
    setPrivacy.mutate(next, {
      onSuccess: () => setDesired(null),
      onError: () => setDesired(null),
    });
  }

  return (
    <Dialog open={open} onOpenChange={value => { if (!pending) onOpenChange(value); }}>
      <DialogContent className="sm:max-w-md" closeLabel="关闭朋友圈权限" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>朋友圈权限</DialogTitle>
          <DialogDescription className="sr-only">设置你和这位好友之间的朋友圈可见性。</DialogDescription>
        </DialogHeader>
        {privacy.isPending && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在读取朋友圈权限…
          </p>
        )}
        {privacy.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>朋友圈权限读取失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(privacy.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void privacy.refetch()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
        {privacy.isSuccess && current && (
          <div className="flex min-w-0 flex-col gap-2">
            <Button
              type="button"
              role="switch"
              aria-checked={current.hide_their_moments}
              variant={current.hide_their_moments ? 'secondary' : 'outline'}
              className="min-h-11 w-full justify-between whitespace-normal text-left"
              disabled={pending}
              onClick={() => toggle('hide_their_moments')}
            >
              <span>不看他（她）的朋友圈</span>
              <span className="shrink-0 text-xs text-muted-foreground">
                {current.hide_their_moments ? '已开启' : '未开启'}
              </span>
            </Button>
            <Button
              type="button"
              role="switch"
              aria-checked={current.hide_my_moments}
              variant={current.hide_my_moments ? 'secondary' : 'outline'}
              className="min-h-11 w-full justify-between whitespace-normal text-left"
              disabled={pending}
              onClick={() => toggle('hide_my_moments')}
            >
              <span>不让他（她）看我的朋友圈</span>
              <span className="shrink-0 text-xs text-muted-foreground">
                {current.hide_my_moments ? '已开启' : '未开启'}
              </span>
            </Button>
          </div>
        )}
        {pending && <p className="text-sm text-muted-foreground" role="status">正在保存…</p>}
        {setPrivacy.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>保存失败</AlertTitle>
            <AlertDescription>{momentsErrorText(setPrivacy.error)}</AlertDescription>
          </Alert>
        )}
      </DialogContent>
    </Dialog>
  );
}
