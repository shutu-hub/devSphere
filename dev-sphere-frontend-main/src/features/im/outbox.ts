import type { OutboxItem, MessageState } from './types'

export interface OutboxSnapshot {
  accountId: string
  serviceOrigin: string
  items: OutboxItem[]
}

export interface OutboxStorage {
  load(accountId: string, serviceOrigin: string): Promise<OutboxItem[]>
  save(accountId: string, serviceOrigin: string, items: OutboxItem[]): Promise<void>
  clear(accountId: string, serviceOrigin: string): Promise<void>
}

export class MemoryOutboxStorage implements OutboxStorage {
  private store = new Map<string, OutboxItem[]>()

  private key(accountId: string, serviceOrigin: string): string {
    return `${serviceOrigin}::${accountId}`
  }

  async load(accountId: string, serviceOrigin: string): Promise<OutboxItem[]> {
    return [...(this.store.get(this.key(accountId, serviceOrigin)) ?? [])]
  }

  async save(accountId: string, serviceOrigin: string, items: OutboxItem[]): Promise<void> {
    this.store.set(this.key(accountId, serviceOrigin), [...items])
  }

  async clear(accountId: string, serviceOrigin: string): Promise<void> {
    this.store.delete(this.key(accountId, serviceOrigin))
  }
}

const NON_RESENDABLE: MessageState[] = ['accepted', 'sent']

export class Outbox {
  private items: OutboxItem[] = []
  private accountId: string | null = null
  private serviceOrigin: string | null = null
  private readonly storage: OutboxStorage

  constructor(storage: OutboxStorage = new MemoryOutboxStorage()) {
    this.storage = storage
  }

  async open(accountId: string, serviceOrigin: string): Promise<void> {
    if (this.accountId && this.accountId !== accountId) {
      await this.flush()
      this.items = []
    }
    this.accountId = accountId
    this.serviceOrigin = serviceOrigin
    this.items = await this.storage.load(accountId, serviceOrigin)
  }

  async clearAccount(): Promise<void> {
    if (this.accountId && this.serviceOrigin) {
      await this.storage.clear(this.accountId, this.serviceOrigin)
    }
    this.items = []
    this.accountId = null
    this.serviceOrigin = null
  }

  list(): OutboxItem[] {
    return [...this.items]
  }

  get(localKey: string): OutboxItem | undefined {
    return this.items.find((item) => item.localKey === localKey)
  }

  getByClientId(clientMessageId: string): OutboxItem | undefined {
    return this.items.find((item) => item.clientMessageId === clientMessageId)
  }

  /** Messages that may be (re)sent. Accepted/sent are never auto-resent. */
  pendingResendable(): OutboxItem[] {
    return this.items.filter((item) => !NON_RESENDABLE.includes(item.state))
  }

  async upsert(item: OutboxItem): Promise<void> {
    const idx = this.items.findIndex((x) => x.localKey === item.localKey)
    if (idx >= 0) this.items[idx] = item
    else this.items.push(item)
    await this.flush()
  }

  async updateState(
    localKey: string,
    state: MessageState,
    error?: OutboxItem['lastError']
  ): Promise<void> {
    const item = this.get(localKey)
    if (!item) return
    if (item.state === 'sent' && state !== 'sent') return
    if (item.state === 'accepted' && (state === 'queued' || state === 'sending')) return
    item.state = state
    item.lastError = error
    if (state === 'sending') item.attempts += 1
    await this.flush()
  }

  async remove(localKey: string): Promise<void> {
    this.items = this.items.filter((item) => item.localKey !== localKey)
    await this.flush()
  }

  async cancel(localKey: string): Promise<void> {
    await this.remove(localKey)
  }

  private async flush(): Promise<void> {
    if (!this.accountId || !this.serviceOrigin) return
    await this.storage.save(this.accountId, this.serviceOrigin, this.items)
  }
}
