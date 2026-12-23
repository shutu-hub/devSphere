import { Settings2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Button } from '../../shared/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, DialogTrigger } from '../../shared/ui/dialog';
import { chatSession } from '../chat/session-runtime';
import { useRtcMedia } from './media-session';

const deviceLabels = { audioinput: '麦克风', videoinput: '摄像头', audiooutput: '扬声器' };

function CallDeviceList({ video }: { video: boolean }) {
  const selected = useRtcMedia(state => state.current?.devices);
  const [devices, setDevices] = useState<MediaDeviceInfo[] | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const kinds: MediaDeviceKind[] = video ? ['audioinput', 'videoinput', 'audiooutput'] : ['audioinput', 'audiooutput'];

  useEffect(() => {
    const media = navigator.mediaDevices;
    let active = true;
    let revision = 0;
    const refresh = () => {
      const current = ++revision;
      void media.enumerateDevices().then(value => {
        if (active && current === revision) setDevices(value);
      }).catch(() => {
        if (active && current === revision) {
          setDevices([]);
          setError('无法读取当前设备。');
        }
      });
    };
    refresh();
    media.addEventListener('devicechange', refresh);
    return () => {
      active = false;
      media.removeEventListener('devicechange', refresh);
    };
  }, []);

  async function select(kind: MediaDeviceKind, id: string) {
    if (pending) return;
    setPending(true);
    setError('');
    try {
      await chatSession.selectCallDevice(kind, id);
    } catch {
      setError(`无法切换${deviceLabels[kind]}，请重试。`);
    } finally {
      setPending(false);
    }
  }

  return <div className="grid gap-4">
    {devices === null && <p role="status">正在读取设备</p>}
    {devices && kinds.map(kind => {
      const relevant = devices.filter(device => device.kind === kind);
      const options = relevant.filter(device => device.deviceId);
      return <section key={kind} aria-label={deviceLabels[kind]} className="grid min-w-0 gap-1">
        <h3 className="text-sm font-medium">{deviceLabels[kind]}</h3>
        {options.map((device, index) => {
          const active = device.deviceId === (selected?.[kind] ?? 'default');
          const name = device.deviceId === 'default' ? `系统默认${deviceLabels[kind]}` : device.label || `${deviceLabels[kind]} ${index + 1}`;
          return <Button key={device.deviceId} variant={active ? 'secondary' : 'outline'} type="button"
            aria-pressed={active} disabled={pending} className="min-h-11 justify-start"
            onClick={() => void select(kind, device.deviceId)}><span className="truncate">{name}</span></Button>;
        })}
        {options.length === 0 && <p className="text-sm text-muted-foreground">
          {relevant.length ? '使用系统默认设备' : '暂无可用设备'}
        </p>}
      </section>;
    })}
    {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
  </div>;
}

export function CallDeviceDialog({ video }: { video: boolean }) {
  const [open, setOpen] = useState(false);
  return <Dialog open={open} onOpenChange={setOpen}>
    <DialogTrigger asChild>
      <Button variant="outline" type="button" className="min-h-11"><Settings2 aria-hidden="true" />设备</Button>
    </DialogTrigger>
    <DialogContent>
      <DialogHeader>
        <DialogTitle>通话设备</DialogTitle>
        <DialogDescription className="sr-only">选择当前通话使用的设备</DialogDescription>
      </DialogHeader>
      {open && <CallDeviceList video={video} />}
    </DialogContent>
  </Dialog>;
}
