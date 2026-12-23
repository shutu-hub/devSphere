import { useMemo, useState } from 'react';
import { LoaderCircle } from 'lucide-react';
import { setContactRemarks } from '../../shared/api/chat';
import type { ContactBatchRemarkResult, ContactBatchRemarkRow, ContactView } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { useChatStore } from '../chat/chat-store';
import { errorText } from '../chat/format';
import { useProfile } from '../chat/queries';
import { FriendPicker } from './friend-picker';
import { contactName, type ProfileState } from './model';
import { retryGuard, runRelationWrite } from './relation-actions';

export const BATCH_CONTACT_REMARK_GUARD_KEY = 'batch-contact-remark';
const MAX_BATCH_REMARK_TARGETS = 100;
const MAX_REMARK_CHARS = 60;

function rowText(row: ContactBatchRemarkRow): string {
  if (row.outcome === 'updated') return '已更新';
  if (row.outcome === 'unchanged') return '未变化';
  if (!row.code) return '未更新';
  switch (row.code) {
    case 'friendship_required':
      return '未更新：你们当前不是好友。';
    case 'invalid_request':
      return '未更新：请求无效。';
    case 'user_not_found':
      return '未更新：用户不可用。';
    case 'friend_request_unavailable':
      return '未更新：关系不可用。';
    default:
      return '未更新。';
  }
}

function BatchResultRow({ row, contact }: { row: ContactBatchRemarkRow; contact?: ContactView }) {
  const profile = useProfile(row.user_id);
  const state: ProfileState = profile.isError ? 'error' : profile.data ? 'ready' : 'loading';
  const name = contactName(profile.data, contact?.remark ?? null, state);
  return (
    <li className="flex min-w-0 items-baseline justify-between gap-3 py-1.5 text-sm">
      <span className="min-w-0 truncate">{name}</span>
      <span
        className={row.outcome === 'error' ? 'shrink-0 text-destructive' : 'shrink-0 text-muted-foreground'}
        data-outcome={row.outcome}
      >
        {rowText(row)}
      </span>
    </li>
  );
}

export function BatchRemarkDialog({
  open,
  onOpenChange,
  contacts,
  onReturnFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  contacts: ContactView[];
  onReturnFocus?: () => void;
}) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [remark, setRemark] = useState('');
  const [busy, setBusy] = useState(false);
  const [retrying, setRetrying] = useState(false);
  const [error, setError] = useState('');
  const [results, setResults] = useState<ContactBatchRemarkResult | null>(null);
  const guard = useChatStore(state => state.guards[BATCH_CONTACT_REMARK_GUARD_KEY]);

  const selected = useMemo(() => new Set(selectedIds), [selectedIds]);
  const contactById = useMemo(() => new Map(contacts.map(contact => [contact.user_id, contact])), [contacts]);
  const limitReached = selectedIds.length >= MAX_BATCH_REMARK_TARGETS;
  const disabledIds = useMemo(() => {
    if (!limitReached) return undefined;
    return new Set(contacts.filter(contact => !selected.has(contact.user_id)).map(contact => contact.user_id));
  }, [contacts, limitReached, selected]);
  const remarkLength = Array.from(remark).length;

  function handleOpenChange(next: boolean) {
    if (busy && !next) return;
    if (!next) setResults(null);
    onOpenChange(next);
  }

  function toggle(userId: string) {
    if (busy) return;
    setError('');
    setResults(null);
    setSelectedIds(previous => {
      if (previous.includes(userId)) return previous.filter(id => id !== userId);
      if (previous.length >= MAX_BATCH_REMARK_TARGETS) return previous;
      return [...previous, userId];
    });
  }

  async function apply() {
    if (busy) return;
    if (selectedIds.length === 0) {
      setError('请至少选择一位好友。');
      return;
    }
    if (selectedIds.length > MAX_BATCH_REMARK_TARGETS) {
      setError('一次最多选择 ' + MAX_BATCH_REMARK_TARGETS + ' 位好友。');
      return;
    }
    if (remarkLength > MAX_REMARK_CHARS) {
      setError('备注不能超过 60 个字符。');
      return;
    }
    if (guard) return;
    setBusy(true);
    setError('');
    setResults(null);
    const result = await runRelationWrite({
      key: BATCH_CONTACT_REMARK_GUARD_KEY,
      targetId: null,
      segments: ['contacts'],
      blocksSending: false,
      write: () => setContactRemarks(selectedIds, remark),
    });
    setBusy(false);
    if (!result.ok) {
      setError(errorText(result.error, {
        friendship_required: '部分好友关系已变化，请重新选择。',
        invalid_request: '批量备注请求无效，请检查后重试。',
      }));
      return;
    }
    setResults(result.result);
  }

  async function retrySync() {
    if (!guard || retrying) return;
    setRetrying(true);
    await retryGuard(guard.key, guard.segments);
    setRetrying(false);
  }

  const updated = results?.results.filter(row => row.outcome === 'updated').length ?? 0;
  const unchanged = results?.results.filter(row => row.outcome === 'unchanged').length ?? 0;
  const failed = results?.results.filter(row => row.outcome === 'error').length ?? 0;

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent
        className="sm:max-w-lg"
        closeLabel="关闭批量备注"
        onCloseAutoFocus={event => {
          event.preventDefault();
          onReturnFocus?.();
        }}
      >
        <DialogHeader>
          <DialogTitle>批量设置备注</DialogTitle>
          <DialogDescription>为选中的好友设置同一条备注。备注仅你自己可见；留空可清除备注。</DialogDescription>
        </DialogHeader>
        {error && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法设置备注</AlertTitle>
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
        {guard?.state === 'failed' && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>操作已提交，联系人列表尚未更新。</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {guard.message ?? '同步尚未完成，请重试刷新。'}
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={retrying}
                onClick={() => void retrySync()}
              >
                {retrying ? '正在重试…' : '重试刷新'}
              </Button>
            </AlertDescription>
          </Alert>
        )}
        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-2">
            <Label>选择好友</Label>
            <span className="text-sm text-muted-foreground" role="status" aria-live="polite">
              已选择 {selectedIds.length} / {MAX_BATCH_REMARK_TARGETS} 位
            </span>
          </div>
          <FriendPicker
            contacts={contacts}
            selectedIds={selectedIds}
            disabledIds={disabledIds}
            onSelect={toggle}
            heightClass="h-64"
            ariaLabel="选择要设置备注的好友"
          />
          <p className="text-xs text-muted-foreground">最多选择 100 位好友。</p>
        </div>
        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="batch-contact-remark">备注</Label>
            <span className="text-sm text-muted-foreground" aria-live="polite">{remarkLength} / {MAX_REMARK_CHARS}</span>
          </div>
          <Input
            id="batch-contact-remark"
            className="h-11"
            maxLength={MAX_REMARK_CHARS}
            disabled={busy}
            value={remark}
            onChange={event => {
              setRemark(event.target.value);
              setError('');
              setResults(null);
            }}
          />
          <p className="text-xs text-muted-foreground">留空应用会清除所选好友的备注。</p>
        </div>
        {results && (
          <section className="flex min-h-0 flex-col gap-2" aria-label="批量备注结果">
            <h3 className="text-sm font-medium">操作结果</h3>
            <p className="text-sm text-muted-foreground" role="status">
              已更新 {updated} 位，未变化 {unchanged} 位，未更新 {failed} 位。
            </p>
            <ul className="max-h-40 overflow-y-auto rounded-md border px-3 py-1">
              {results.results.map(row => (
                <BatchResultRow key={row.user_id} row={row} contact={contactById.get(row.user_id)} />
              ))}
            </ul>
          </section>
        )}
        {guard?.state === 'pending' && (
          <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在更新联系人列表…
          </p>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" className="h-11" disabled={busy} onClick={() => handleOpenChange(false)}>
            关闭
          </Button>
          <Button
            type="button"
            variant="secondary"
            className="h-11"
            disabled={busy || Boolean(guard)}
            aria-busy={busy}
            onClick={() => void apply()}
          >
            {busy ? '正在应用…' : '应用备注'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
