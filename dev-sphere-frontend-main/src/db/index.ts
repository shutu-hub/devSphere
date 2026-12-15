export type DbScope = {
  env: string
  serviceOrigin: string
  accountId: string
}

function scopeKey(scope: DbScope): string {
  return `${scope.env}::${scope.serviceOrigin}::${scope.accountId}`
}

/** Lightweight account-scoped KV store (memory + optional localStorage). */
export class AccountKvDb {
  private memory = new Map<string, string>()
  private current: DbScope | null = null
  private closed = false

  open(scope: DbScope): void {
    this.closed = false
    this.current = scope
  }

  close(): void {
    this.closed = true
    this.current = null
  }

  isOpen(): boolean {
    return !this.closed && this.current != null
  }

  private requireScope(): DbScope {
    if (!this.current || this.closed) {
      throw new Error('Account DB is closed')
    }
    return this.current
  }

  private fullKey(key: string): string {
    return `${scopeKey(this.requireScope())}::${key}`
  }

  get(key: string): string | null {
    const full = this.fullKey(key)
    if (this.memory.has(full)) return this.memory.get(full) ?? null
    if (typeof localStorage === 'undefined') return null
    try {
      return localStorage.getItem(`ds.db.${full}`)
    } catch {
      return null
    }
  }

  set(key: string, value: string): void {
    const full = this.fullKey(key)
    this.memory.set(full, value)
    if (typeof localStorage === 'undefined') return
    try {
      localStorage.setItem(`ds.db.${full}`, value)
    } catch {
      // quota / private mode — memory still holds value for this session
    }
  }

  remove(key: string): void {
    const full = this.fullKey(key)
    this.memory.delete(full)
    if (typeof localStorage === 'undefined') return
    try {
      localStorage.removeItem(`ds.db.${full}`)
    } catch {
      // ignore
    }
  }

  clearNamespace(prefix: string): void {
    const scope = this.requireScope()
    const needle = `${scopeKey(scope)}::${prefix}`
    for (const key of [...this.memory.keys()]) {
      if (key.startsWith(needle)) this.memory.delete(key)
    }
    if (typeof localStorage === 'undefined') return
    try {
      const toRemove: string[] = []
      for (let i = 0; i < localStorage.length; i += 1) {
        const k = localStorage.key(i)
        if (k && k.startsWith(`ds.db.${needle}`)) toRemove.push(k)
      }
      for (const k of toRemove) localStorage.removeItem(k)
    } catch {
      // ignore
    }
  }
}

export const accountDb = new AccountKvDb()
