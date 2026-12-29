import { Mic } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Button } from '../../shared/ui/button';

type View = {
  type?: 'phase' | 'error' | 'copy';
  phase?: 'connecting' | 'recording' | 'finishing';
  text?: string;
  code?: string;
  unknown?: boolean;
};

declare global {
  interface Window {
    syncwaveDictationOverlay?: {
      read(): Promise<View | undefined>;
      stop(): Promise<void>;
      cancel(): Promise<void>;
      copy(): Promise<void>;
      subscribe(listener: (view: View) => void): () => void;
    };
  }
}

export function DictationOverlay() {
  const [view, setView] = useState<View>({ phase: 'connecting' });
  const api = window.syncwaveDictationOverlay;
  useEffect(() => {
    if (!api) return;
    let ready = true;
    let updated = false;
    const unsubscribe = api.subscribe(value => {
      updated = true;
      setView(value);
    });
    void api.read().then(value => { if (ready && !updated && value) setView(value); }).catch(() => {});
    return () => { ready = false; unsubscribe(); };
  }, [api]);
  const label = view.type === 'copy'
    ? view.unknown ? '请检查原输入框。' : '可复制转写结果。'
    : view.type === 'error' ? errorMessage(view.code)
      : view.phase === 'recording' ? '正在听…'
        : view.phase === 'finishing' ? '正在完成转写…' : '正在连接语音服务…';
  return (
    <main className="flex h-screen min-w-0 flex-col gap-2 overflow-hidden rounded-lg border bg-background p-3 text-foreground">
      <p className="flex items-center gap-2 text-sm font-medium" role={view.type === 'error' ? 'alert' : 'status'}>
        <Mic className="size-4 shrink-0" aria-hidden="true" />{label}
      </p>
      <p className="min-h-0 flex-1 overflow-y-auto whitespace-pre-wrap break-words text-sm">{view.text}</p>
      <div className="flex shrink-0 justify-end gap-2">
        {view.type === 'copy' && <Button type="button" className="h-11" onClick={() => void api?.copy().catch(() => {})}>复制</Button>}
        {view.type === 'phase' && view.phase === 'recording'
          && <Button type="button" className="h-11" onClick={() => void api?.stop().catch(() => {})}>结束</Button>}
        <Button type="button" className="h-11" variant="outline" onClick={() => void api?.cancel().catch(() => {})}>
          {view.type === 'copy' || view.type === 'error' ? '关闭' : '取消'}
        </Button>
      </div>
    </main>
  );
}

function errorMessage(code: string | undefined) {
  if (code === 'protected_target') return '此输入位置无法使用语音输入。';
  if (code === 'no_speech') return '没有检测到语音。';
  if (code === 'mic_denied') return '麦克风未授权。';
  if (code === 'mic_busy') return '通话正在使用麦克风。';
  return '语音输入失败，请重试。';
}
