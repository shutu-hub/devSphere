import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  ArrowRight, AtSign, CircleAlert, Eye, EyeOff, LoaderCircle, LockKeyhole, Minus, Square, UserRound, X,
} from 'lucide-react';
import { desktop, type AuthError, type AuthUser } from '../../shared/api/desktop';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { BrandMark, BrandWordmark } from '../../shared/ui/brand-mark';
import { Button } from '../../shared/ui/button';
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from '../../shared/ui/card';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import { chatSession } from '../chat/session-runtime';
import { useMomentsStore } from '../moments/store';

function authenticatedUser(result: unknown): AuthUser | null {
  if (!result || typeof result !== 'object') return null;
  const value = result as { ok?: boolean; authenticated?: boolean; user?: AuthUser };
  return value.ok && value.authenticated && value.user ? value.user : null;
}

type AuthPageProps = {
  expired: boolean;
  initialError?: string;
  onAuthenticated: (user: AuthUser) => void;
};

function authMessage(error: AuthError): string {
  switch (error.code) {
    case 'invalid_credentials': return '用户名或密码不正确。';
    case 'invalid_request': return '请检查输入内容。';
    case 'invalid_json': return '请求格式不正确。';
    case 'payload_too_large': return '输入内容过长。';
    case 'unsupported_media_type': return '请求格式不受支持。';
    case 'username_taken': return '用户名已被占用。';
    case 'invalid_refresh_token': return '会话已过期，请重新登录。';
    case 'unauthorized': return '请先登录。';
    case 'dependency_unavailable': return '身份服务暂时不可用，请稍后再试。';
    case 'network_error': return '无法连接身份服务，请确认后端已启动。';
    case 'timeout': return '身份服务请求超时。';
    case 'cancelled': return '请求已取消。';
    default: return error.message;
  }
}

function AuthWindowHeader() {
  const control = async (action: 'minimize' | 'toggleMaximize' | 'close') => {
    try { await desktop()[action](); } catch { /* The OS window may already be closing. */ }
  };
  return (
    <header className="flex h-[51px] shrink-0 items-center border-b bg-muted select-none">
      <div className="title-drag flex flex-1 items-center gap-2 px-4 [-webkit-app-region:drag]">
        <BrandMark className="size-5" />
        <span className="text-sm font-medium">同频</span>
      </div>
      <div className="flex pr-2 [-webkit-app-region:no-drag] [&>button]:w-12">
        <Button variant="ghost" size="icon" className="rounded-none" aria-label="最小化" onClick={() => void control('minimize')}><Minus aria-hidden="true" /></Button>
        <Button variant="ghost" size="icon" className="rounded-none" aria-label="最大化或还原" onClick={() => void control('toggleMaximize')}><Square aria-hidden="true" /></Button>
        <Button variant="ghost" size="icon" className="rounded-none" aria-label="关闭窗口" onClick={() => void control('close')}><X aria-hidden="true" /></Button>
      </div>
    </header>
  );
}

function AuthPage({ expired, initialError, onAuthenticated }: AuthPageProps) {
  const [mode, setMode] = useState<'login' | 'register'>('login');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [error, setError] = useState(initialError ?? '');
  const [pending, setPending] = useState(false);

  const switchMode = () => {
    setMode(current => current === 'login' ? 'register' : 'login');
    setPassword('');
    setShowPassword(false);
    setError('');
  };

  const copy = mode === 'login'
    ? {
        title: '登录',
        submit: '登录',
        pending: '登录中…',
        prompt: '还没有账号？',
        switchLabel: '去注册',
      }
    : {
        title: '注册',
        description: '创建账号，开始你的对话。',
        submit: '注册',
        pending: '注册中…',
        prompt: '已有账号？',
        switchLabel: '去登录',
      };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (pending) return;
    setError('');
    setPending(true);
    try {
      if (mode === 'register') {
        const registered = await desktop().auth.register({
          username,
          password,
          ...(displayName.length > 0 ? { display_name: displayName } : {}),
        });
        if (!registered.ok) {
          setError(authMessage(registered.error));
          return;
        }
      }
      const loggedIn = await desktop().auth.login({ username, password });
      if (!loggedIn.ok) {
        setError(authMessage(loggedIn.error));
        return;
      }
      const current = await desktop().auth.me();
      if (!current.ok) {
        setError(authMessage(current.error));
        return;
      }
      if (!current.authenticated) {
        setError('会话未能建立，请重试。');
        return;
      }
      onAuthenticated(current.user);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : '无法完成认证。');
    } finally {
      setPending(false);
    }
  };

  return (
    <div className="desktop-workspace flex h-dvh flex-col overflow-hidden rounded-[14px] border bg-background text-foreground">
      <AuthWindowHeader />
      <main className="flex min-h-0 flex-1 flex-col overflow-y-auto bg-muted p-4 sm:p-6">
        <Card className="mx-auto my-auto grid w-full max-w-[920px] shrink-0 gap-0 overflow-hidden rounded-2xl border-border p-0 shadow-lg md:min-h-[480px] md:grid-cols-[minmax(0,5fr)_minmax(0,6fr)]">
          <aside className="hidden flex-col items-center justify-center gap-6 border-r bg-secondary/55 p-8 text-center md:flex">
            <div aria-hidden="true" className="relative flex size-36 items-center justify-center">
              <div className="absolute inset-0 rounded-[2.75rem] border border-primary/10" />
              <div className="absolute inset-5 rounded-[2rem] border border-primary/10" />
              <span className="relative flex size-20 items-center justify-center rounded-2xl border bg-background p-2.5">
                <BrandMark className="size-full" />
              </span>
            </div>
            <BrandWordmark className="w-28" label="同频 Syncwave" />
          </aside>
          <div className="flex flex-col justify-center px-5 py-8 sm:px-9 sm:py-10">
            <div className="mx-auto flex w-full max-w-sm flex-col">
              <CardHeader className="gap-2 p-0">
                <CardTitle className="text-[28px] leading-tight tracking-tight" role="heading" aria-level={1}>{copy.title}</CardTitle>
                {copy.description && <CardDescription className="leading-6">{copy.description}</CardDescription>}
              </CardHeader>
              <form className="mt-6 flex flex-col gap-4" onSubmit={event => void submit(event)} noValidate aria-busy={pending}>
                <CardContent className="flex flex-col gap-4 p-0">
                  {expired && (
                    <Alert role="alert">
                      <CircleAlert aria-hidden="true" />
                      <AlertTitle>会话已过期</AlertTitle>
                      <AlertDescription>请重新登录。</AlertDescription>
                    </Alert>
                  )}
                  {error && (
                    <Alert variant="destructive" role="alert" aria-live="assertive">
                      <CircleAlert aria-hidden="true" />
                      <AlertTitle>无法完成操作</AlertTitle>
                      <AlertDescription>{error}</AlertDescription>
                    </Alert>
                  )}
                  <div className="flex flex-col gap-2">
                    <Label htmlFor="auth-username">用户名</Label>
                    <div className="relative">
                      <AtSign className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
                      <Input
                        id="auth-username"
                        name="username"
                        autoComplete="username"
                        autoCapitalize="none"
                        spellCheck={false}
                        placeholder={mode === 'register' ? '输入用户名' : undefined}
                        className="h-12 rounded-xl pl-9 md:text-[15px]"
                        aria-describedby={mode === 'register' ? 'auth-username-hint' : undefined}
                        autoFocus
                        required
                        disabled={pending}
                        value={username}
                        onChange={event => setUsername(event.target.value)}
                      />
                    </div>
                    {mode === 'register' && (
                      <p id="auth-username-hint" className="text-xs leading-5 text-muted-foreground">
                        3–32 位小写字母、数字或下划线
                      </p>
                    )}
                  </div>
                  {mode === 'register' && (
                    <div className="flex flex-col gap-2">
                      <Label htmlFor="auth-display-name">显示名称（可选）</Label>
                      <div className="relative">
                        <UserRound className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
                        <Input
                          id="auth-display-name"
                          name="display_name"
                          autoComplete="name"
                          placeholder="选填"
                          className="h-12 rounded-xl pl-9 md:text-[15px]"
                          disabled={pending}
                          value={displayName}
                          onChange={event => setDisplayName(event.target.value)}
                        />
                      </div>
                    </div>
                  )}
                  <div className="flex flex-col gap-2">
                    <Label htmlFor="auth-password">密码</Label>
                    <div className="relative">
                      <LockKeyhole className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
                      <Input
                        id="auth-password"
                        name="password"
                        type={showPassword ? 'text' : 'password'}
                        autoComplete={mode === 'login' ? 'current-password' : 'new-password'}
                        placeholder={mode === 'register' ? '输入密码' : undefined}
                        className="h-12 rounded-xl pl-9 pr-12 md:text-[15px]"
                        aria-describedby={mode === 'register' ? 'auth-password-hint' : undefined}
                        required
                        disabled={pending}
                        value={password}
                        onChange={event => setPassword(event.target.value)}
                      />
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon"
                        className="absolute top-0.5 right-0.5 rounded-lg"
                        aria-controls="auth-password"
                        disabled={pending}
                        onClick={() => setShowPassword(current => !current)}
                      >
                        {showPassword ? <EyeOff aria-hidden="true" /> : <Eye aria-hidden="true" />}
                        <span className="sr-only">{showPassword ? '隐藏密码' : '显示密码'}</span>
                      </Button>
                    </div>
                    {mode === 'register' && (
                      <p id="auth-password-hint" className="text-xs leading-5 text-muted-foreground">
                        8–128 个字符
                      </p>
                    )}
                  </div>
                </CardContent>
                <CardFooter className="flex-col gap-2 p-0 pt-1">
                  <Button type="submit" className="h-12 w-full rounded-xl text-[15px]" disabled={pending} aria-busy={pending}>
                    {pending && <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
                    <span>{pending ? copy.pending : copy.submit}</span>
                    {!pending && <ArrowRight aria-hidden="true" />}
                  </Button>
                  <div className="flex items-center justify-center gap-0.5">
                    <span className="text-sm text-muted-foreground">{copy.prompt}</span>
                    <Button type="button" variant="link" className="h-11 px-2" disabled={pending} onClick={switchMode}>
                      {copy.switchLabel}
                    </Button>
                  </div>
                </CardFooter>
              </form>
            </div>
          </div>
        </Card>
      </main>
    </div>
  );
}

function AuthLoading() {
  return (
    <div className="flex min-h-dvh flex-col items-center justify-center gap-4 bg-muted/30 p-6" role="status" aria-live="polite">
      <span className="flex size-12 items-center justify-center rounded-xl border border-border/70 bg-card p-2 shadow-sm">
        <BrandMark className="size-full" />
      </span>
      <div className="flex items-center gap-2 text-sm text-muted-foreground">
        <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        正在检查会话…
      </div>
    </div>
  );
}

export function AuthGate({ render }: { render: (user: AuthUser) => ReactNode }) {
  const queryClient = useQueryClient();
  const accountRef = useRef<string | null>(null);
  const auth = useQuery({
    queryKey: ['auth', 'me'],
    queryFn: async () => {
      const result = await desktop().auth.me();
      if (!result.ok) throw new Error(authMessage(result.error));
      return result;
    },
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  });
  const onAuthenticated = (user: AuthUser) => {
    queryClient.setQueryData(['auth', 'me'], { ok: true, authenticated: true, user });
  };
  const authenticatedUserId = authenticatedUser(auth.data)?.id ?? null;

  useEffect(() => {
    if (accountRef.current === authenticatedUserId) return;
    accountRef.current = authenticatedUserId;
    queryClient.removeQueries({ queryKey: ['moments'] });
    if (authenticatedUserId) useMomentsStore.getState().startAccount(authenticatedUserId);
    else useMomentsStore.getState().stopSession();
  }, [authenticatedUserId, queryClient]);

  useEffect(() => {
    const user = authenticatedUser(auth.data);
    if (user) {
      void chatSession.start(user, queryClient).catch(() => {});
    } else {
      chatSession.stop();
    }
  }, [auth.data, auth.isError, queryClient]);

  useEffect(() => desktop().auth.onExpired(() => {
    chatSession.stop();
    queryClient.setQueryData(['auth', 'me'], { ok: true, authenticated: false, expired: true });
    void queryClient.invalidateQueries({ queryKey: ['auth', 'me'] });
  }), [queryClient]);

  if (auth.isPending) {
    return <AuthLoading />;
  }
  if (auth.isError) {
    return <AuthPage expired={false} initialError={auth.error.message} onAuthenticated={onAuthenticated} />;
  }
  if (!auth.data.authenticated) {
    return <AuthPage expired={auth.data.expired} onAuthenticated={onAuthenticated} />;
  }
  return <>{render(auth.data.user)}</>;
}
