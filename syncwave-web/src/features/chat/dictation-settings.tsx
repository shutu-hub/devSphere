import { useEffect, useState, type KeyboardEvent } from 'react';
import { Button } from '../../shared/ui/button';
import { Input } from '../../shared/ui/input';
import { Label } from '../../shared/ui/label';
import {
  defaultDictationPreferences, readDictationPreferences, shortcutText, type DictationPreferences,
} from '../../shared/lib/dictation-preferences';

export function DictationSettings() {
  const api = window.syncwave?.dictation;
  const [draft, setDraft] = useState<DictationPreferences>();
  const [registered, setRegistered] = useState(false);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let current = true;
    if (!api) return;
    void Promise.all([api.available(), api.preferences()]).then(([available, value]) => {
      if (!current || !available || !value) return;
      setDraft(value.preferences);
      setRegistered(value.registered);
    }).catch(() => {});
    return () => { current = false; };
  }, [api]);
  if (!draft || !api) return null;

  function capture(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === 'Tab') return;
    event.preventDefault();
    if (event.key === 'Escape' || event.repeat || event.nativeEvent.isComposing || event.metaKey) return;
    if (/^(Control|Shift|Alt)(Left|Right)$/.test(event.code)) return;
    const next = readDictationPreferences({
      ...draft, key: event.code, control: event.ctrlKey, shift: event.shiftKey, alt: event.altKey,
    });
    if (!next) return setError('请使用 Ctrl 或 Alt 加空格、字母、数字或功能键。');
    setError('');
    setDraft(next);
  }

  async function save(value: DictationPreferences) {
    if (!api) return;
    setSaving(true);
    setError('');
    try {
      const failure = await api.savePreferences(value);
      if (failure) {
        setError(failure === 'shortcut_unavailable'
          ? '此快捷键无法注册，已保留原设置。'
          : failure === 'session_busy' ? '请先结束本次语音输入。' : '无法保存语音输入设置。');
        return;
      }
      setDraft(value);
      setRegistered(value.global);
    } catch {
      setError('无法保存语音输入设置。');
    } finally {
      setSaving(false);
    }
  }

  return (
    <section className="flex flex-col gap-3" aria-labelledby="settings-dictation-title">
      <h3 id="settings-dictation-title" className="font-semibold">语音输入</h3>
      <div className="grid gap-3 rounded-xl border p-4">
        <div className="flex flex-wrap items-center gap-3">
          <Label htmlFor="dictation-shortcut">快捷键</Label>
          <Input id="dictation-shortcut" aria-describedby={error ? 'dictation-settings-error' : undefined}
            className="w-48" readOnly value={shortcutText(draft)} onKeyDown={capture} disabled={saving} />
        </div>
        <div className="flex flex-wrap items-center gap-2" role="group" aria-label="触发方式">
          <Button type="button" variant={draft.mode === 'hold' ? 'secondary' : 'outline'} disabled={saving}
            aria-pressed={draft.mode === 'hold'} onClick={() => setDraft({ ...draft, mode: 'hold' })}>按住说话</Button>
          <Button type="button" variant={draft.mode === 'toggle' ? 'secondary' : 'outline'} disabled={saving}
            aria-pressed={draft.mode === 'toggle'} onClick={() => setDraft({ ...draft, mode: 'toggle' })}>按键开始和结束</Button>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" variant="outline" aria-pressed={draft.global} disabled={saving} onClick={() =>
            setDraft({ ...draft, global: !draft.global, consent: draft.consent || !draft.global })}>Windows 全局快捷键</Button>
          {draft.global && !registered && <span className="text-sm text-muted-foreground">保存后启用</span>}
        </div>
        {draft.global && <p className="text-sm text-muted-foreground">关闭窗口后同频退到系统托盘。语音将发送到百炼转写服务。</p>}
        {error && <p id="dictation-settings-error" role="alert" className="text-sm text-destructive">{error}</p>}
        <div className="flex flex-wrap gap-2">
          <Button type="button" disabled={saving} onClick={() => void save(draft)}>{saving ? '正在保存…' : '保存'}</Button>
          <Button type="button" variant="ghost" disabled={saving} onClick={() => void save(defaultDictationPreferences)}>恢复默认</Button>
        </div>
      </div>
    </section>
  );
}
