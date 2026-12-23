import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { Camera, LoaderCircle, RefreshCw } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import { cn } from '../../shared/lib/utils';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { MomentCard } from './moment-card';
import { MomentFeedCover } from './cover-banner';
import { useMomentsFeed } from './queries';
import { flattenPageItems } from './model';
import { momentsErrorText } from './format';

export function MomentsFeed({
  user,
  onCompose,
}: {
  user: AuthUser;
  onCompose: () => void;
}) {
  const navigate = useNavigate();
  const feed = useMomentsFeed(user.id);
  const items = flattenPageItems(feed.data?.pages);
  const [scrolled, setScrolled] = useState(false);

  return (
    <div
      className="min-h-0 flex-1 overflow-y-auto scroll-pt-12"
      onScroll={event => setScrolled(event.currentTarget.scrollTop >= 148)}
    >
      <header className={cn('sticky top-0 z-10', scrolled && 'border-b bg-background')}>
        <div className="relative mx-auto flex h-12 w-full max-w-[880px] items-center justify-end px-2 sm:px-4">
          <h1 className={scrolled ? 'absolute left-1/2 -translate-x-1/2 text-sm font-semibold' : 'sr-only'}>朋友圈</h1>
          <div className={cn('flex items-center rounded-lg', !scrolled && 'bg-background/95')}>
            <Button variant="ghost" size="icon" aria-label="刷新朋友圈" title="刷新朋友圈" disabled={feed.isFetching} onClick={() => void feed.refetch()}>
              <RefreshCw aria-hidden="true" />
            </Button>
            <Button variant="ghost" size="icon" aria-label="发布朋友圈" title="发布朋友圈" onClick={onCompose}>
              <Camera aria-hidden="true" />
            </Button>
          </div>
        </div>
      </header>
      <div className="mx-auto -mt-12 w-full max-w-[880px]">
        <MomentFeedCover user={user} onOpenProfile={() => navigate('/moments/users/' + user.id)} />
      </div>
      <div className="mx-auto flex w-full max-w-2xl flex-col px-3 pb-10 sm:px-6">
        {feed.isPending && (
          <div className="flex flex-col gap-3" role="status" aria-live="polite">
            <p className="flex items-center gap-2 text-sm text-muted-foreground">
              <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              正在加载朋友圈…
            </p>
            {[0, 1].map(index => (
              <div key={index} className="flex flex-col gap-3 rounded-lg border p-4" aria-hidden="true">
                <div className="flex items-center gap-2">
                  <div className="size-8 rounded-full bg-muted" />
                  <div className="h-4 w-24 rounded bg-muted" />
                </div>
                <div className="h-4 w-3/4 rounded bg-muted" />
                <div className="h-32 w-full rounded bg-muted" />
              </div>
            ))}
          </div>
        )}
        {feed.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>朋友圈加载失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(feed.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void feed.refetch()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
        {feed.isSuccess && items.length === 0 && (
          <Empty>
            <EmptyHeader>
              <EmptyMedia variant="icon"><Camera aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>还没有朋友圈</EmptyTitle>
            </EmptyHeader>
          </Empty>
        )}
        {items.length > 0 && (
          <div className="flex flex-col">
            {items.map(moment => (
              <MomentCard
                key={moment.id}
                moment={moment}
                viewerId={user.id}
                timeline
                onOpenDetail={() => navigate(`/moments/${moment.id}`, { state: { focusComment: true } })}
                onOpenUser={userId => navigate(`/moments/users/${userId}`)}
              />
            ))}
          </div>
        )}
        {feed.isSuccess && feed.hasNextPage && (
          <Button
            type="button"
            variant="outline"
            className="mt-4 h-11"
            disabled={feed.isFetchingNextPage}
            onClick={() => void feed.fetchNextPage()}
          >
            {feed.isFetchingNextPage ? '加载中…' : '加载更多'}
          </Button>
        )}
        {feed.isFetchNextPageError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>加载更多失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(feed.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void feed.fetchNextPage()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        )}
      </div>
    </div>
  );
}
