import { LoaderCircle } from 'lucide-react';
import type { RoomSummary } from '../../shared/api/chat-types';
import { Button } from '../../shared/ui/button';
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
} from '../../shared/ui/sheet';
import { useDirectPeer } from '../chat/chat-parts';
import { ContactProfilePanel } from './contact-profile';

export function DirectInfoSheet({
  open,
  onOpenChange,
  room,
  currentUserId,
  onRestoreFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  room: RoomSummary;
  currentUserId: string;
  onRestoreFocus?: () => void;
}) {
  const { peerId } = useDirectPeer(room, currentUserId);
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="right"
        className="flex w-full flex-col gap-0 p-0 sm:max-w-[400px]"
        closeLabel="关闭联系人资料"
        onCloseAutoFocus={event => { event.preventDefault(); onRestoreFocus?.(); }}
      >
        <SheetHeader className="sr-only">
          <SheetTitle>联系人资料</SheetTitle>
          <SheetDescription>好友资料与联系人操作</SheetDescription>
        </SheetHeader>
        {peerId ? (
          <ContactProfilePanel userId={peerId} selfId={currentUserId} headerClassName="pr-16 sm:pr-16" />
        ) : (
          <div className="flex min-h-0 flex-1 items-center justify-center p-6" role="status">
            <LoaderCircle className="mr-2 size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            <span className="text-sm text-muted-foreground">正在加载联系人资料…</span>
          </div>
        )}
        <SheetFooter className="shrink-0 border-t p-4">
          <SheetClose asChild>
            <Button type="button" variant="outline" className="h-11 w-full">
              关闭
            </Button>
          </SheetClose>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  );
}
