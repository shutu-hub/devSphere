import { useNavigate } from 'react-router-dom';
import { Camera, LoaderCircle } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { useContacts, useProfile } from '../chat/queries';
import { contactName, remarkFor } from '../contacts/model';
import { MomentCard } from './moment-card';
import { MomentCoverBanner } from './cover-banner';
import { MomentUserAvatar } from './moments-user';
import { useUserMoments } from './queries';
import { flattenPageItems } from './model';
import { momentsErrorCode, momentsErrorText } from './format';

export function UserMomentsPage({
  user,
  userId,
  onCompose,
}: {
  user: AuthUser;
  userId: string;
  onCompose: () => void;
}) {
  const navigate = useNavigate();
  const profile = useProfile(userId);
  const contacts = useContacts();
  const moments = useUserMoments(userId);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = contactName(profile.data, remarkFor(contacts.data, userId), state);
  const isSelf = userId === user.id;
  const items = flattenPageItems(moments.data?.pages);

  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="relative mx-auto flex w-full max-w-[720px] flex-col gap-5 px-4 py-5 sm:px-6">
        <section className="flex flex-wrap items-center gap-3 rounded-xl border bg-muted/45 p-4" aria-label="用户资料">
          <MomentUserAvatar userId={userId} className="size-14 shrink-0 rounded-lg" />
          <div className="flex min-w-24 flex-1 flex-col">
            <span className="truncate text-lg font-semibold">{name}</span>
            {profile.data && (
              <span className="truncate text-sm text-muted-foreground">@{profile.data.username}</span>
            )}
          </div>
          {isSelf && (
            <Button type="button" className="h-11" onClick={onCompose}>
              <Camera aria-hidden="true" />发布
            </Button>
          )}
        </section>
        <MomentCoverBanner userId={userId} isSelf={isSelf} />
        {moments.isPending && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载朋友圈…
          </p>
        )}
        {moments.isError && (
          (() => {
            const code = momentsErrorCode(moments.error);
            if (code === 'profile_not_found' || code === 'forbidden' || code === 'friendship_required') {
              return (
                <Empty>
                  <EmptyHeader>
                    <EmptyTitle>无法查看该用户的朋友圈</EmptyTitle>
                  </EmptyHeader>
                  <EmptyContent>
                    <Button type="button" variant="outline" className="h-11" onClick={() => navigate('/moments')}>
                      返回朋友圈
                    </Button>
                  </EmptyContent>
                </Empty>
              );
            }
            return (
              <Alert variant="destructive" role="alert">
                <AlertTitle>朋友圈加载失败</AlertTitle>
                <AlertDescription className="flex flex-col items-start gap-2">
                  {momentsErrorText(moments.error)}
                  <Button type="button" variant="outline" className="h-11" onClick={() => void moments.refetch()}>
                    重试
                  </Button>
                </AlertDescription>
              </Alert>
            );
          })()
        )}
        {moments.isSuccess && items.length === 0 && (
          <Empty>
            <EmptyHeader>
              <EmptyMedia variant="icon"><Camera aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>还没有朋友圈</EmptyTitle>
            </EmptyHeader>
            {isSelf && (
              <EmptyContent>
                <Button type="button" className="h-11" onClick={onCompose}>
                  发布朋友圈
                </Button>
              </EmptyContent>
            )}
          </Empty>
        )}
        {items.length > 0 && (
          <div className="flex flex-col gap-3">
            {items.map(moment => (
              <MomentCard
                key={moment.id}
                moment={moment}
                viewerId={user.id}
                onOpenDetail={() => navigate(`/moments/${moment.id}`)}
                onOpenUser={id => navigate(`/moments/users/${id}`)}
              />
            ))}
          </div>
        )}
        {moments.isSuccess && moments.hasNextPage && (
          <Button
            type="button"
            variant="outline"
            className="h-11"
            disabled={moments.isFetchingNextPage}
            onClick={() => void moments.fetchNextPage()}
          >
            {moments.isFetchingNextPage ? '加载中…' : '加载更多'}
          </Button>
        )}
        {moments.isFetchNextPageError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>加载更多失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(moments.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void moments.fetchNextPage()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
      </div>
    </div>
  );
}
