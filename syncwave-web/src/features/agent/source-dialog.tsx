import { useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import type { AgentSourceSelection } from '../../shared/api/agent';
import { getMessagesBySeq } from '../../shared/api/chat';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '../../shared/ui/dialog';
import { RoomTitle } from '../chat/chat-parts';
import { useMessages, useRooms } from '../chat/queries';

export function AgentSourceDialog({ userId, onClose, onAttach, restoreFocus }: {
  userId: string; onClose: () => void; onAttach: (value: AgentSourceSelection) => void; restoreFocus: () => void;
}) {
  const rooms = useRooms();
  const roomsById = rooms.data ?? {};
  const [roomId, setRoomId] = useState<string | null>(null);
  const [selected, setSelected] = useState<number[]>([]);
  const messages = useMessages(roomId);
  const data = messages.data;
  const recent = data?.orderedIds.slice(-50).reverse().map(id => data.byId[id])
    .filter(message => message.content_type === 'text/plain' && message.recalled_at === null) ?? [];
  const stillVisible = selected.every(seq => recent.some(message => message.room_seq === seq));
  const verify = useMutation({
    mutationFn: async ({ roomId, sequences }: AgentSourceSelection) => {
      const expected = new Map(recent.filter(message => sequences.includes(message.room_seq))
        .map(message => [message.room_seq, message]));
      const page = await getMessagesBySeq(roomId, sequences);
      const stored = new Map(page.messages.map(message => [message.room_seq, message]));
      if (page.omitted_seqs.length || page.messages.length !== sequences.length ||
        !sequences.every(sequence => {
          const shown = expected.get(sequence);
          const message = stored.get(sequence);
          return shown && message && message.room_id === roomId && message.id === shown.id &&
            message.recalled_at === null && message.content_type === 'text/plain' && message.content === shown.content;
        })) {
        throw new Error('所选消息暂不可引用。请稍后重试或重新选择。');
      }
      return { roomId, sequences };
    },
  });

  return <Dialog open onOpenChange={open => { if (!open) onClose(); }}>
    <DialogContent className="flex max-h-[85dvh] w-[calc(100vw-1.5rem)] flex-col sm:max-w-2xl" closeLabel="关闭聊天来源"
      onCloseAutoFocus={event => { event.preventDefault(); restoreFocus(); }}>
      <DialogHeader>
        <DialogTitle>{roomId ? '选择消息' : '添加聊天内容'}</DialogTitle>
        <DialogDescription>最多选择 20 条文字。发送后，Agent 可以将这些原文交给 OpenAI。本轮不保存在普通对话中。</DialogDescription>
      </DialogHeader>
      {roomId && <Button type="button" variant="ghost" className="self-start" disabled={verify.isPending}
        onClick={() => { verify.reset(); setRoomId(null); setSelected([]); }}>
        返回会话
      </Button>}
      <div className="min-h-0 overflow-y-auto">
        {!roomId && (
          rooms.isError ? <p role="alert" className="p-2 text-sm">无法读取会话。</p>
            : rooms.isPending ? <p role="status" className="p-2 text-sm">正在读取会话…</p>
              : <div className="flex flex-col gap-1" aria-label="可选会话">
                {Object.values(roomsById).filter(room => room.status === 'active').map(room => (
                  <Button key={room.id} type="button" variant="ghost" className="justify-start" onClick={() => setRoomId(room.id)}>
                    <RoomTitle room={room} currentUserId={userId} />
                  </Button>
                ))}
              </div>
        )}
        {roomId && (
          messages.isError ? <p role="alert" className="p-2 text-sm">无法读取该会话。</p>
            : messages.isPending ? <p role="status" className="p-2 text-sm">正在读取消息…</p>
              : recent.length === 0 ? <p className="p-2 text-sm text-muted-foreground">没有可选的文字消息。</p>
                : <div className="flex flex-col gap-1">
                  {recent.map(message => {
                    const checked = selected.includes(message.room_seq);
                    return <Button
                      key={message.id}
                      type="button"
                      variant={checked ? 'secondary' : 'outline'}
                      aria-pressed={checked}
                      disabled={verify.isPending || (!checked && selected.length >= 20)}
                      className="h-auto min-h-11 justify-start whitespace-normal py-2 text-left"
                      onClick={() => {
                        verify.reset();
                        setSelected(current => checked ? current.filter(seq => seq !== message.room_seq) : [...current, message.room_seq]);
                      }}
                    >
                      <span className="line-clamp-3 min-w-0 wrap-break-word">{message.content}</span>
                    </Button>;
                  })}
                </div>
        )}
      </div>
      {verify.isError && <p role="alert" className="text-sm">{verify.error.message}</p>}
      <DialogFooter>
        <Button type="button" variant="outline" onClick={onClose}>取消</Button>
        <Button type="button" disabled={!roomId || selected.length === 0 || !stillVisible || verify.isPending}
          onClick={() => { if (roomId && stillVisible) verify.mutate({ roomId, sequences: selected }, { onSuccess: onAttach }); }}>
          {verify.isPending ? '正在核对…' : `添加${selected.length > 0 ? ` ${selected.length} 条` : ''}`}
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>;
}
