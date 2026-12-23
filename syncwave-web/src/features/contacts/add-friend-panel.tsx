import { useState, type FormEvent } from 'react';
import { ArrowLeft, LoaderCircle, Search } from 'lucide-react';
import { lookupUserByUsername } from '../../shared/api/chat';
import type { UserProfile } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { errorText } from '../chat/format';
import { AddFriendAction } from './add-friend-action';
import { ProfileCard } from './profile-card';

const USERNAME_PATTERN = /^[A-Za-z0-9_]{3,32}$/;

export function AddFriendPanel({
  currentUserId,
  onBack,
}: {
  currentUserId: string;
  onBack?: () => void;
}) {
  const [username, setUsername] = useState('');
  const [found, setFound] = useState<UserProfile | null>(null);
  const [lookupPending, setLookupPending] = useState(false);
  const [lookupError, setLookupError] = useState('');

  async function lookup(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const value = username.trim();
    if (lookupPending) return;
    if (!USERNAME_PATTERN.test(value)) {
      setFound(null);
      setLookupError('请输入 3–32 位字母、数字或下划线组成的用户名。');
      return;
    }
    setLookupPending(true);
    setFound(null);
    setLookupError('');
    try {
      const user = await lookupUserByUsername(value);
      if (user.id === currentUserId) {
        setLookupError('不能添加自己。');
        return;
      }
      setFound(user);
    } catch (error) {
      setLookupError(errorText(error, { user_not_found: '未找到该用户。' }));
    } finally {
      setLookupPending(false);
    }
  }

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-2 border-b px-3 py-2">
        {onBack && (
          <Button type="button" variant="ghost" size="icon" className="h-11 w-11 sm:hidden" aria-label="返回通讯录" onClick={onBack}>
            <ArrowLeft aria-hidden="true" />
          </Button>
        )}
        <h2 className="min-w-0 flex-1 truncate text-base font-semibold">添加朋友</h2>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
        <form className="flex flex-col gap-2" onSubmit={event => void lookup(event)}>
          <Label htmlFor="add-friend-username">用户名</Label>
          <div className="flex gap-2">
            <Input
              id="add-friend-username"
              className="h-11"
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              maxLength={32}
              disabled={lookupPending}
              value={username}
              onChange={event => {
                setUsername(event.target.value);
                setFound(null);
                setLookupError('');
              }}
            />
            <Button
              type="submit"
              variant="outline"
              className="h-11 shrink-0"
              disabled={lookupPending || username.trim().length === 0}
              aria-busy={lookupPending}
            >
              {lookupPending
                ? <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
                : <Search aria-hidden="true" />}
              {lookupPending ? '查找中…' : '查找'}
            </Button>
          </div>
        </form>
        {lookupError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法查找用户</AlertTitle>
            <AlertDescription>{lookupError}</AlertDescription>
          </Alert>
        )}
        {found && (
          <div className="flex flex-col gap-4" role="status" aria-label={`查找到用户${found.display_name || found.username}`}>
            <ProfileCard profile={found} state="ready" />
            <AddFriendAction targetId={found.id} profile={found} autoFocusMessage />
          </div>
        )}
      </div>
    </div>
  );
}
