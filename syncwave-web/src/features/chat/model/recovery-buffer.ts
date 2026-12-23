import { utf8ByteLength } from '../../../shared/lib/bytes.ts';

export const RECOVERY_MAX_FRAMES = 256;
export const RECOVERY_MAX_BYTES = 1024 * 1024;
export const RECOVERY_MAX_AGE_MS = 30000;

export type BufferedRealtimeFrame = {
  connectionId: string;
  frame: string;
  at: number;
  roomId?: string;
};

export type RecoveryBuffer = {
  frames: BufferedRealtimeFrame[];
  bytes: number;
  oldestAt: number | null;
};

export type RecoveryOverflow = 'frames' | 'bytes' | 'age' | null;

export function emptyRecoveryBuffer(): RecoveryBuffer {
  return { frames: [], bytes: 0, oldestAt: null };
}

export function recoveryBufferOverflow(buffer: RecoveryBuffer, now: number): RecoveryOverflow {
  if (buffer.frames.length > RECOVERY_MAX_FRAMES) return 'frames';
  if (buffer.bytes > RECOVERY_MAX_BYTES) return 'bytes';
  if (buffer.oldestAt !== null && now - buffer.oldestAt > RECOVERY_MAX_AGE_MS) return 'age';
  return null;
}

export function appendRecoveryFrame(
  buffer: RecoveryBuffer,
  frame: BufferedRealtimeFrame,
): { buffer: RecoveryBuffer; overflow: RecoveryOverflow } {
  if (buffer.frames.length >= RECOVERY_MAX_FRAMES) {
    return { buffer, overflow: 'frames' };
  }
  const bytes = utf8ByteLength(frame.frame);
  if (buffer.bytes + bytes > RECOVERY_MAX_BYTES) {
    return { buffer, overflow: 'bytes' };
  }
  if (buffer.oldestAt !== null && frame.at - buffer.oldestAt > RECOVERY_MAX_AGE_MS) {
    return { buffer, overflow: 'age' };
  }
  return {
    buffer: {
      frames: [...buffer.frames, frame],
      bytes: buffer.bytes + bytes,
      oldestAt: buffer.oldestAt ?? frame.at,
    },
    overflow: null,
  };
}

export function drainRecoveryBuffer(buffer: RecoveryBuffer): {
  frames: BufferedRealtimeFrame[];
  buffer: RecoveryBuffer;
} {
  return { frames: buffer.frames, buffer: emptyRecoveryBuffer() };
}
