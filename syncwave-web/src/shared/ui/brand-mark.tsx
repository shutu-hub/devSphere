import brandMarkUrl from '../../../assets/workspace-brand-symbol.png';
import brandWordmarkUrl from '../../../assets/workspace-brand-wordmark.png';
import { cn } from '../lib/utils';

export function BrandMark({ className = 'size-5', label }: { className?: string; label?: string }) {
  return (
    <img
      src={brandMarkUrl}
      className={cn('object-contain', className)}
      alt={label ?? ''}
      aria-hidden={label ? undefined : true}
      draggable={false}
    />
  );
}

export function BrandWordmark({ className, label }: { className?: string; label?: string }) {
  return (
    <img src={brandWordmarkUrl} className={cn('object-contain', className)} alt={label ?? ''} draggable={false} />
  );
}
