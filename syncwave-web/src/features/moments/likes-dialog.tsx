import { LoaderCircle } from 'lucide-react';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import { useMomentLikes } from './queries';
import { flattenLikeUsers } from './model';
import { MomentUserAvatar, MomentUserName } from './moments-user';
import { momentsErrorText } from './format';

export function MomentLikesDialog({
  momentId,
  open,
  onOpenChange,
}: {
  momentId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const likes = useMomentLikes(momentId, open);
  const items = flattenLikeUsers(likes.data?.pages);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[80vh] w-[calc(100vw-2rem)] max-w-md overflow-y-auto" closeLabel="关闭点赞列表">
        <DialogHeader>
          <DialogTitle>点赞</DialogTitle>
          <DialogDescription className="sr-only">点赞用户列表</DialogDescription>
        </DialogHeader>
        {likes.isPending && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载点赞…
          </p>
        )}
        {likes.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>点赞列表加载失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(likes.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void likes.refetch()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
        {likes.isSuccess && items.length === 0 && (
          <p className="text-sm text-muted-foreground">还没有人点赞。</p>
        )}
        {items.length > 0 && (
          <ul className="flex max-h-80 flex-col gap-1 overflow-y-auto" aria-label="点赞用户">
            {items.map(item => (
              <li key={item.user_id} className="flex items-center gap-3 py-1">
                <MomentUserAvatar userId={item.user_id} />
                <MomentUserName userId={item.user_id} />
              </li>
            ))}
          </ul>
        )}
        {likes.hasNextPage && (
          <Button
            type="button"
            variant="outline"
            className="h-11"
            disabled={likes.isFetchingNextPage}
            onClick={() => void likes.fetchNextPage()}
          >
            {likes.isFetchingNextPage ? '加载中…' : '加载更多'}
          </Button>
        )}
        {likes.isFetchNextPageError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>加载更多失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(likes.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void likes.fetchNextPage()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
      </DialogContent>
    </Dialog>
  );
}
