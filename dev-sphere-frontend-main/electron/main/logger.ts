type LogLevel = 'info' | 'warn' | 'error'

function emit(level: LogLevel, message: string, extra?: Record<string, unknown>): void {
  const payload = {
    ts: new Date().toISOString(),
    level,
    message,
    ...sanitize(extra)
  }
  const line = JSON.stringify(payload)
  if (level === 'error') console.error(line)
  else if (level === 'warn') console.warn(line)
  else console.info(line)
}

function sanitize(extra?: Record<string, unknown>): Record<string, unknown> | undefined {
  if (!extra) return undefined
  const blocked = /token|password|cookie|authorization|credential/i
  const out: Record<string, unknown> = {}
  for (const [key, value] of Object.entries(extra)) {
    if (blocked.test(key)) {
      out[key] = '[redacted]'
      continue
    }
    out[key] = value
  }
  return out
}

export const logger = {
  info(message: string, extra?: Record<string, unknown>): void {
    emit('info', message, extra)
  },
  warn(message: string, extra?: Record<string, unknown>): void {
    emit('warn', message, extra)
  },
  error(message: string, extra?: Record<string, unknown>): void {
    emit('error', message, extra)
  }
}
