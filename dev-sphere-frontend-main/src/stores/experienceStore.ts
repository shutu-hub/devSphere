import { ref } from 'vue'
import { defineStore } from 'pinia'
import type { Message } from '../features/im/types'
import type { ExperienceRecord, ExperienceStageId } from '../features/social/types'
import * as socialService from '../services/socialService'
import { FIXTURE_EXPERIENCE_CHAT } from '../features/social/fixtureData'
import { useSessionStore } from './sessionStore'
import { useSocialStore } from './socialStore'

function toMessages(experienceId: string, seed = true): Message[] {
  if (!seed) return []
  return FIXTURE_EXPERIENCE_CHAT.map((item, index) => ({
    localKey: `exp-${experienceId}-${index}`,
    roomId: `experience:${experienceId}`,
    senderId: item.senderId,
    senderName: item.senderId === '10001' ? '周然' : '林予',
    content: { kind: 'text' as const, text: item.text },
    state: 'sent' as const,
    createdAt: Date.UTC(2026, 10, 27, 10, index)
  }))
}

export const useExperienceStore = defineStore('desktop-experience', () => {
  const record = ref<ExperienceRecord | null>(null)
  const status = ref<'idle' | 'loading' | 'ready' | 'error'>('idle')
  const error = ref<string | null>(null)
  const label = ref<string | null>(null)
  const messages = ref<Message[]>([])
  let gen = 0

  function applyCap(token: number, result: Awaited<ReturnType<typeof socialService.getExperience>>): boolean {
    if (token !== gen) return false
    if (result.status === 'fixture' || result.status === 'available') {
      record.value = result.data
      label.value = result.status === 'fixture' ? result.label : null
      status.value = 'ready'
      error.value = null
      return true
    }
    error.value = result.reason ?? '体验不可用'
    status.value = 'error'
    return false
  }

  async function load(experienceId: string): Promise<void> {
    const token = ++gen
    status.value = 'loading'
    error.value = null
    const result = await socialService.getExperience(experienceId)
    if (!applyCap(token, result) || token !== gen) return
    messages.value = record.value?.bothJoined ? toMessages(experienceId) : []
  }

  async function join(): Promise<void> {
    if (!record.value) return
    const token = gen
    const snapshot = record.value
    const result = await socialService.joinExperience(snapshot.id, 'self')
    if (token !== gen) return
    applyCap(token, result)
  }

  async function advance(toStage: ExperienceStageId): Promise<void> {
    if (!record.value) return
    const token = gen
    const previous = record.value
    const result = await socialService.advanceExperience(previous.id, toStage)
    if (token !== gen) return
    if (result.status === 'fixture' || result.status === 'available') {
      record.value = result.data
      label.value = result.status === 'fixture' ? result.label : label.value
      error.value = null
      return
    }
    record.value = previous
    error.value = result.reason ?? '服务拒绝了该阶段转换'
  }

  function sendLocal(text: string): void {
    const rec = record.value
    if (!rec?.bothJoined) return
    const session = useSessionStore()
    const selfId = session.snapshot.user?.id ?? '10001'
    messages.value = [
      ...messages.value,
      {
        localKey: `exp-local-${Date.now()}`,
        roomId: `experience:${rec.id}`,
        senderId: selfId,
        senderName: session.snapshot.user?.displayName ?? '我',
        content: { kind: 'text', text },
        state: 'sent',
        createdAt: Date.now()
      }
    ]
  }

  async function continuePrivateChat(): Promise<string | null> {
    const rec = record.value
    if (!rec) return null
    if (rec.stage !== 'chat') {
      error.value = '体验尚未结束，完成「聊彼此」阶段后才能继续私聊。'
      return null
    }
    if (!rec.continueRoomId) {
      error.value = '结束后继续私聊需要真实服务返回合法 roomId。当前无该契约。'
      return null
    }
    const roomId = await useSocialStore().tryContact(rec.peer.userId)
    if (!roomId) {
      error.value = useSocialStore().contactHint ?? '无法打开真人私聊'
    }
    return roomId
  }

  function leave(): void {
    gen += 1
    record.value = null
    messages.value = []
    status.value = 'idle'
  }

  return {
    record,
    status,
    error,
    label,
    messages,
    load,
    join,
    advance,
    sendLocal,
    continuePrivateChat,
    leave
  }
})
