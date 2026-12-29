import { Mic, Square } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent, type RefObject } from 'react';
import type { DictationPreferenceState, DictationUpdate } from '../../shared/api/desktop';
import { MAX_MESSAGE_CONTENT_BYTES, utf8ByteLength } from '../../shared/lib/bytes';
import {
  defaultDictationPreferences, matchesDictationKey, releasesDictationKey, shortcutText,
} from '../../shared/lib/dictation-preferences';
import { Button } from '../../shared/ui/button';
import { useChatStore } from './chat-store';

type View = {
  phase: 'connecting' | 'recording' | 'finishing' | 'consent' | 'copy' | 'error';
  text?: string;
};
type Draft = ReturnType<typeof useChatStore.getState>['drafts'][string];
type Target = {
  id: string;
  node: HTMLTextAreaElement;
  draft: Draft | undefined;
  start: number;
  end: number;
  moved: boolean;
  held: boolean;
};

const errors: Record<string, string> = {
  no_speech: '没有检测到语音。',
  mic_denied: '麦克风未授权，请在系统设置中开启。',
  mic_busy: '通话正在使用麦克风。',
  device_lost: '麦克风已断开。',
  unauthorized: '登录已失效，请重新登录。',
  rate_limited: '语音输入请求过多，请稍后再试。',
  session_busy: '另一个语音输入会话正在进行。',
};

export function useComposerDictation(
  roomId: string, account: string, editor: RefObject<HTMLTextAreaElement | null>,
  composing: RefObject<boolean>, disabled: boolean,
) {
  const active = useRef<Target | null>(null);
  const copied = useRef<string | null>(null);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const disabledRef = useRef(disabled);
  disabledRef.current = disabled;
  const [available, setAvailable] = useState(false);
  const [view, setView] = useState<View>();
  const settings = useRef<DictationPreferenceState>({ preferences: defaultDictationPreferences, registered: false });
  const [shortcut, setShortcut] = useState(shortcutText(defaultDictationPreferences));
  const hotkey = useRef<(event: 'press' | 'release' | 'cancel') => void>(() => {});
  const api = window.syncwave?.dictation;

  useEffect(() => {
    if (!api) return;
    let disposed = false;
    void api.available().then(value => { if (!disposed) setAvailable(value); }).catch(() => {});
    const setPreferences = (value: DictationPreferenceState | null) => {
      if (!value || disposed) return;
      settings.current = value;
      setShortcut(shortcutText(value.preferences));
    };
    let changedPreferences = false;
    const unsubscribePreferences = api.onPreferences(value => {
      changedPreferences = true;
      setPreferences(value);
    });
    void api.preferences().then(value => { if (!changedPreferences) setPreferences(value); }).catch(() => {});
    const unsubscribeHotkey = api.onHotkey(event => hotkey.current(event));
    const onUpdate = (event: DictationUpdate) => {
      const target = active.current;
      if (!target || target.id !== event.id) return;
      if (event.type === 'phase') return setView(before => ({ phase: event.phase, text: before?.text }));
      if (event.type === 'partial') {
        return setView(before => ({ phase: before?.phase === 'finishing' ? 'finishing' : 'recording', text: event.text }));
      }
      active.current = null;
      void api.clearHotkey().catch(() => {});
      if (event.type === 'error') return setView({ phase: 'error', text: errors[event.code] ?? '语音输入失败，请重试。' });
      if (event.type !== 'final') return setView(undefined);
      const state = useChatStore.getState();
      const node = target.node;
      const draft = state.drafts[roomId]?.text ?? '';
      const next = draft.slice(0, target.start) + event.text + draft.slice(target.end);
      const focus = document.activeElement;
      if (!target.moved && document.hasFocus() && !composing.current && !disabledRef.current
        && (focus === node || focus?.closest('[data-dictation-actions]'))
        && state.accountId === account && state.selectedRoomId === roomId && state.drafts[roomId] === target.draft
        && editor.current === node && node.isConnected && node.selectionStart === target.start
        && node.selectionEnd === target.end && utf8ByteLength(next) <= MAX_MESSAGE_CONTENT_BYTES) {
        state.setDraft(roomId, next);
        const end = target.start + event.text.length;
        requestAnimationFrame(() => {
          if (editor.current === node && document.hasFocus() && document.activeElement === focus
            && useChatStore.getState().drafts[roomId]?.text === next) {
            node.focus();
            node.setSelectionRange(end, end);
          }
        });
        void api.discard(event.id).catch(() => {});
        return setView(undefined);
      }
      copied.current = event.id;
      setView({ phase: 'copy', text: event.text });
      copyTimer.current = setTimeout(() => { copied.current = null; setView(undefined); }, 30_000);
    };
    const unsubscribe = api.onUpdate(onUpdate);
    const release = (event: globalThis.KeyboardEvent) => {
      const target = active.current;
      if (target?.held && !settings.current.registered && releasesDictationKey(settings.current.preferences, event)) {
        target.held = false;
        void api.stop(target.id).catch(() => {});
      }
    };
    const invalidate = () => { if (active.current) active.current.moved = true; };
    window.addEventListener('keyup', release);
    window.addEventListener('blur', invalidate);
    return () => {
      disposed = true;
      unsubscribe();
      unsubscribePreferences();
      unsubscribeHotkey();
      window.removeEventListener('keyup', release);
      window.removeEventListener('blur', invalidate);
      if (active.current) void api.cancel(active.current.id).catch(() => {});
      if (copied.current) void api.discard(copied.current).catch(() => {});
      active.current = null;
      copied.current = null;
      clearTimeout(copyTimer.current);
    };
  }, [account, roomId, editor, composing, api]);

  function start(held: boolean) {
    const node = editor.current;
    if (!api || !node || disabled || composing.current || !available || active.current) return;
    if (!settings.current.preferences.consent) return setView({ phase: 'consent' });
    clearTimeout(copyTimer.current);
    copied.current = null;
    const target: Target = {
      id: crypto.randomUUID(), node, draft: useChatStore.getState().drafts[roomId],
      start: node.selectionStart, end: node.selectionEnd, moved: false, held,
    };
    active.current = target;
    setView({ phase: 'connecting' });
    const failed = (code: string) => {
      if (active.current !== target) return;
      active.current = null;
      setView({ phase: 'error', text: errors[code] ?? '无法启动语音输入。' });
    };
    void api.start(target.id).then(code => { if (code) failed(code); }, () => failed('unavailable'));
  }

  function cancel() {
    const id = active.current?.id ?? copied.current;
    active.current = null;
    copied.current = null;
    clearTimeout(copyTimer.current);
    if (id) void api?.cancel(id).catch(() => {});
    void api?.clearHotkey().catch(() => {});
    setView(undefined);
  }

  function press() {
    const target = active.current;
    if (target && settings.current.preferences.mode === 'toggle') void api?.stop(target.id).catch(() => {});
    else if (!target) start(settings.current.preferences.mode === 'hold');
  }

  hotkey.current = event => {
    if (event === 'cancel') return cancel();
    const target = active.current;
    if (event === 'release') {
      if (target?.held) {
        target.held = false;
        void api?.stop(target.id).catch(() => {});
      } else if (!target) {
        void api?.clearHotkey().catch(() => {});
      }
      return;
    }
    if (target || document.activeElement === editor.current) press();
    else void api?.clearHotkey().catch(() => {});
  };

  return {
    available, view, cancel, shortcut,
    invalidate: () => { if (active.current) active.current.moved = true; },
    select: (node: HTMLTextAreaElement) => {
      const target = active.current;
      if (target && (node.selectionStart !== target.start || node.selectionEnd !== target.end)) target.moved = true;
    },
    keyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => {
      if (event.key === 'Escape' && (active.current || copied.current || view?.phase === 'consent')) {
        event.preventDefault();
        cancel();
        return true;
      }
      if (!available || settings.current.registered || !matchesDictationKey(settings.current.preferences, event.nativeEvent)
        || composing.current || event.nativeEvent.isComposing) return false;
      event.preventDefault();
      if (!event.repeat) press();
      return true;
    },
    button: () => {
      if (active.current) void api?.stop(active.current.id).catch(() => {});
      else start(false);
    },
    consent: () => {
      const preferences = { ...settings.current.preferences, consent: true };
      void api?.savePreferences(preferences).then(error => {
        if (error) return setView({ phase: 'error', text: '无法保存语音输入设置。' });
        settings.current = { ...settings.current, preferences };
        editor.current?.focus();
        start(false);
      }).catch(() => setView({ phase: 'error', text: '无法保存语音输入设置。' }));
    },
    copy: () => {
      const id = copied.current;
      if (id) void api?.copy(id).then(success => { if (success) cancel(); }, () => {});
    },
  };
}

type Controls = ReturnType<typeof useComposerDictation>;

export function ComposerDictationButton({ controls, disabled }: { controls: Controls; disabled: boolean }) {
  const active = controls.view?.phase === 'connecting' || controls.view?.phase === 'recording';
  const label = active ? '停止录音' : '语音输入';
  return (
    <Button type="button" size="icon" variant="ghost" className="col-start-3 row-start-1 size-11" data-dictation-actions
      title={active ? label : `语音输入 (${controls.shortcut})`} aria-label={label}
      disabled={disabled || controls.view?.phase === 'finishing'}
      onMouseDown={event => event.preventDefault()} onClick={controls.button}>
      {active ? <Square aria-hidden="true" /> : <Mic aria-hidden="true" />}
    </Button>
  );
}

export function ComposerDictationPreview({ controls }: { controls: Controls }) {
  const view = controls.view;
  if (!view) return null;
  const status = {
    connecting: '正在连接语音服务…', recording: '正在听…', finishing: '正在完成转写…',
    consent: '语音将发送到百炼转写服务。', copy: '原输入位置已变化，可复制转写结果。', error: '',
  }[view.phase];
  return (
    <div data-dictation-actions className="mb-2 flex min-w-0 flex-wrap items-center gap-2 rounded-lg border px-3 py-1.5">
      <div className="min-w-24 flex-1">
        <p role={view.phase === 'error' ? 'alert' : 'status'} className="text-sm">{view.phase === 'error' ? view.text : status}</p>
        {view.text && view.phase !== 'error' && <p className="max-h-24 overflow-y-auto break-words text-sm">{view.text}</p>}
      </div>
      {view.phase === 'consent' && <Button type="button" className="h-11" onClick={controls.consent}>同意并录音</Button>}
      {view.phase === 'copy' && <Button type="button" className="h-11" onClick={controls.copy}>复制</Button>}
      <Button type="button" className="h-11" variant="ghost" onClick={controls.cancel}>
        {view.phase === 'copy' || view.phase === 'error' ? '关闭' : '取消'}
      </Button>
    </div>
  );
}
