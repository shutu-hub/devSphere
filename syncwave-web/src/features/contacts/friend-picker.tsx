import { useLayoutEffect, useMemo, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Check } from 'lucide-react';
import type { ContactView } from '../../shared/api/chat-types';
import { useProfile } from '../chat/queries';
import { UserAvatar } from '@/shared/components/user-avatar';
import { Button } from '../../shared/ui/button';
import { contactName } from './model';

function PickerRow({
  contact,
  selected,
  disabled,
  onSelect,
  start,
  index,
  measureElement,
}: {
  contact: ContactView;
  selected: boolean;
  disabled: boolean;
  onSelect: () => void;
  start: number;
  index: number;
  measureElement: (element: HTMLDivElement | null) => void;
}) {
  const profile = useProfile(contact.user_id);
  const state = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = contactName(profile.data, contact.remark, state);
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    element.style.transform = `translateY(${start}px)`;
    measureElement(element);
  }, [measureElement, start]);
  return (
    <div ref={ref} data-index={index} className="absolute top-0 left-0 w-full">
      <Button
        type="button"
        variant={selected ? 'secondary' : 'ghost'}
        className="h-14 w-full justify-start gap-3 whitespace-normal p-2 text-left"
        aria-pressed={selected}
        disabled={disabled}
        data-contact-id={contact.user_id}
        onClick={onSelect}
      >
        <UserAvatar profile={profile.data ?? null} />
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm font-medium">{name}</span>
          <span className="truncate text-xs text-muted-foreground">
            {profile.data ? `@${profile.data.username}` : state === 'error' ? '资料暂不可用' : '加载中…'}
          </span>
        </span>
        {selected && <Check className="size-4 shrink-0" aria-hidden="true" />}
      </Button>
    </div>
  );
}

export function FriendPicker({
  contacts,
  selectedIds = [],
  disabledIds,
  onSelect,
  heightClass = 'h-64',
  ariaLabel = '好友列表',
}: {
  contacts: ContactView[];
  selectedIds?: string[];
  disabledIds?: ReadonlySet<string>;
  onSelect: (userId: string) => void;
  heightClass?: string;
  ariaLabel?: string;
}) {
  const parentRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLDivElement>(null);
  const selected = useMemo(() => new Set(selectedIds), [selectedIds]);
  // @tanstack/react-virtual exposes imperative measurement APIs; React Compiler skips this hook by design.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: contacts.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 56,
    overscan: 6,
    getItemKey: index => contacts[index]?.user_id ?? index,
  });
  const totalSize = virtualizer.getTotalSize();
  useLayoutEffect(() => {
    if (canvasRef.current) canvasRef.current.style.height = `${totalSize}px`;
  }, [totalSize]);
  return (
    <div
      ref={parentRef}
      className={`${heightClass} min-h-0 overflow-y-auto rounded-md border`}
      role="group"
      aria-label={ariaLabel}
    >
      <div ref={canvasRef} className="relative w-full">
        {virtualizer.getVirtualItems().map(item => {
          const contact = contacts[item.index];
          if (!contact) return null;
          return (
            <PickerRow
              key={contact.user_id}
              contact={contact}
              selected={selected.has(contact.user_id)}
              disabled={Boolean(disabledIds?.has(contact.user_id))}
              start={item.start}
              index={item.index}
              measureElement={virtualizer.measureElement}
              onSelect={() => onSelect(contact.user_id)}
            />
          );
        })}
      </div>
    </div>
  );
}
