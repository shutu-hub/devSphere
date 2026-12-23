import { useEffect, useRef, useState } from 'react';
import { Download, LoaderCircle } from 'lucide-react';
import { desktop, type FileError } from '../../shared/api/desktop';
import { createClientMsgId } from '../../shared/lib/random-id';
import { Button } from '../../shared/ui/button';

export function FileSaveButton({
  fileId,
  messageId,
  label = '保存',
}: {
  fileId: string;
  messageId: string;
  label?: string;
}) {
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState('');
  const [error, setError] = useState('');
  const aliveRef = useRef(true);
  const operationRef = useRef<string | null>(null);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      const operationId = operationRef.current;
      operationRef.current = null;
      if (operationId) void desktop().files.cancelOperation(operationId).catch(() => {});
    };
  }, []);

  async function save() {
    if (saving) return;
    const operationId = createClientMsgId();
    operationRef.current = operationId;
    setSaving(true);
    setStatus('');
    setError('');
    try {
      const result = await desktop().files.saveFile({
        operationId,
        fileId,
        context: { kind: 'message', messageId },
      });
      if (operationRef.current === operationId) operationRef.current = null;
      if (!aliveRef.current) return;
      if (result.status === 'saved') {
        setStatus('已保存。');
      } else if (result.status === 'failed') {
        setError((result.error as FileError).message);
      }
    } catch {
      if (operationRef.current === operationId) operationRef.current = null;
      if (aliveRef.current) setError('无法保存文件。');
    } finally {
      if (aliveRef.current) setSaving(false);
    }
  }

  return (
    <span className="flex flex-wrap items-center gap-2">
      <Button
        type="button"
        variant="outline"
        className="h-11"
        disabled={saving}
        aria-busy={saving}
        onClick={() => void save()}
      >
        {saving
          ? <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          : <Download aria-hidden="true" />}
        {saving ? '保存中…' : label}
      </Button>
      {status && <span role="status" className="text-xs text-muted-foreground">{status}</span>}
      {error && <span role="alert" className="text-xs text-destructive">{error}</span>}
    </span>
  );
}
