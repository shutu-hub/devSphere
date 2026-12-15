import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type {
  DiscoveryFilters,
  DiscoveryPerson,
  HostMessage,
  ProfileHint,
  PublicProfile,
  SocialIntent
} from '../features/social/types'
import { personMatchesFilters } from '../features/social/mappers'
import * as socialService from '../services/socialService'
import { useSessionStore } from './sessionStore'
import { useContactStore } from './contactStore'

const DEFAULT_FILTERS: DiscoveryFilters = {
  intent: 'interest',
  query: '',
  plan: '周末街拍',
  city: '杭州',
  time: '周末',
  preference: '慢慢认识'
}

export const useSocialStore = defineStore('desktop-social', () => {
  const filters = ref<DiscoveryFilters>({ ...DEFAULT_FILTERS })
  const people = ref<DiscoveryPerson[]>([])
  const selectedUserId = ref<string | null>(null)
  const discoverStatus = ref<'idle' | 'loading' | 'ready' | 'empty' | 'error'>('idle')
  const discoverError = ref<string | null>(null)
  const discoverLabel = ref<string | null>(null)
  const profile = ref<PublicProfile | null>(null)
  const profileStatus = ref<'idle' | 'loading' | 'ready' | 'error' | 'missing'>('idle')
  const profileError = ref<string | null>(null)
  const profileLabel = ref<string | null>(null)
  const hostMessages = ref<HostMessage[]>([])
  const hostFollowUps = ref<string[]>([])
  const hostStatus = ref<'idle' | 'streaming' | 'error' | 'ready'>('idle')
  const hostError = ref<string | null>(null)
  const hostLabel = ref<string | null>(null)
  const contactHint = ref<string | null>(null)
  let discoverGen = 0
  let profileGen = 0
  let hostAbort: AbortController | null = null
  let hostGen = 0

  const visiblePeople = computed(() =>
    people.value.filter((person) => personMatchesFilters(person, filters.value))
  )

  const selectedPerson = computed(
    () => visiblePeople.value.find((p) => p.userId === selectedUserId.value) ?? visiblePeople.value[1] ?? visiblePeople.value[0] ?? null
  )

  const selfId = computed(() => useSessionStore().snapshot.user?.id ?? '10001')

  function setFilters(patch: Partial<DiscoveryFilters>): void {
    filters.value = { ...filters.value, ...patch }
    if (selectedUserId.value && !visiblePeople.value.some((p) => p.userId === selectedUserId.value)) {
      selectedUserId.value = visiblePeople.value.find((p) => !p.node.isSelf)?.userId ?? null
    }
  }

  function resetFilters(): void {
    filters.value = { ...DEFAULT_FILTERS }
  }

  function selectPerson(userId: string): void {
    selectedUserId.value = userId
  }

  async function loadDiscover(): Promise<void> {
    const token = ++discoverGen
    discoverStatus.value = 'loading'
    discoverError.value = null
    const result = await socialService.discoverPeople()
    if (token !== discoverGen) return
    if (result.status === 'fixture' || result.status === 'available') {
      people.value = result.data
      discoverLabel.value = result.status === 'fixture' ? result.label : null
      selectedUserId.value = people.value.find((p) => p.userId === '10002')?.userId ?? people.value[0]?.userId ?? null
      discoverStatus.value = visiblePeople.value.length ? 'ready' : 'empty'
      return
    }
    people.value = []
    discoverLabel.value = null
    discoverError.value = result.reason ?? '发现服务不可用'
    discoverStatus.value = 'error'
  }

  async function loadProfile(userId: string, hint?: ProfileHint): Promise<void> {
    const token = ++profileGen
    profileStatus.value = 'loading'
    profileError.value = null
    profile.value = null
    const result = await socialService.getPublicProfile(userId, selfId.value, hint)
    if (token !== profileGen) return
    if (result.status === 'fixture' || result.status === 'available') {
      profile.value = result.data
      profileLabel.value = result.status === 'fixture' ? result.label : null
      profileStatus.value = 'ready'
      return
    }
    profileLabel.value = null
    profileError.value = result.reason ?? '无法加载公开资料'
    profileStatus.value = result.reason?.includes('未找到') ? 'missing' : 'error'
  }

  function leaveProfile(): void {
    profileGen += 1
    profileStatus.value = 'idle'
    profile.value = null
    profileError.value = null
  }

  function beginHost(userId: string, name: string): void {
    hostGen += 1
    hostAbort?.abort()
    hostAbort = null
    hostMessages.value = [
      {
        id: 'host-hello',
        role: 'host',
        text: `你好，我是${name}的公开 AI 接待。可以问她授权公开的摄影和生活故事。我不是她本人，也不是你的私人 Agent。`,
        citations: []
      }
    ]
    hostFollowUps.value = ['为什么开始摄影？', '她喜欢怎样的周末？']
    hostStatus.value = 'ready'
    hostError.value = null
    hostLabel.value = '演示数据'
    void userId
  }

  async function askHost(userId: string, prompt: string): Promise<void> {
    const text = prompt.trim()
    if (!text) return
    hostAbort?.abort()
    const ac = new AbortController()
    hostAbort = ac
    const token = ++hostGen
    hostMessages.value = [
      ...hostMessages.value,
      { id: `u-${token}`, role: 'user', text, citations: [] },
      { id: `h-${token}`, role: 'host', text: '', citations: [], pending: true }
    ]
    hostStatus.value = 'streaming'
    hostError.value = null
    const result = await socialService.hostChat(userId, text, ac.signal)
    if (token !== hostGen) return
    if (result.status === 'fixture' || result.status === 'available') {
      hostLabel.value = result.status === 'fixture' ? result.label : hostLabel.value
      const idx = hostMessages.value.findIndex((m) => m.id === `h-${token}`)
      if (idx >= 0) {
        const next = [...hostMessages.value]
        next[idx] = {
          id: `h-${token}`,
          role: 'host',
          text: result.data.text,
          citations: result.data.citations,
          pending: false
        }
        hostMessages.value = next
      }
      hostFollowUps.value = result.data.followUps
      hostStatus.value = 'ready'
      return
    }
    hostStatus.value = 'error'
    hostError.value = result.reason ?? '接待失败'
    hostMessages.value = hostMessages.value.filter((m) => m.id !== `h-${token}`)
  }

  function stopHost(): void {
    hostAbort?.abort()
    hostAbort = null
    hostGen += 1
    hostStatus.value = 'ready'
    hostMessages.value = hostMessages.value.map((m) =>
      m.pending ? { ...m, pending: false, text: m.text || '（已停止）' } : m
    )
  }

  function leaveHost(): void {
    stopHost()
    hostMessages.value = []
    hostFollowUps.value = []
  }

  async function tryContact(userId: string): Promise<string | null> {
    contactHint.value = null
    const result = await socialService.contactPerson(userId)
    if (result.status === 'available') return result.data.roomId
    contactHint.value =
      result.status === 'fixture' ? '演示数据不能打开真实会话' : (result.reason ?? '无法联系本人')
    return null
  }

  async function applyThenExplain(userId: string): Promise<void> {
    const contacts = useContactStore()
    const ok = await contacts.applyFriend(userId, '你好，想认识你')
    contactHint.value = ok
      ? '好友申请已发送。通过后且服务返回合法会话 ID，才能打开真人聊天。'
      : contacts.applyError ?? '申请失败'
  }

  function reset(): void {
    discoverGen += 1
    profileGen += 1
    leaveHost()
    people.value = []
    profile.value = null
    contactHint.value = null
  }

  function setIntent(intent: SocialIntent): void {
    setFilters({ intent })
  }

  return {
    filters,
    people,
    visiblePeople,
    selectedUserId,
    selectedPerson,
    discoverStatus,
    discoverError,
    discoverLabel,
    profile,
    profileStatus,
    profileError,
    profileLabel,
    hostMessages,
    hostFollowUps,
    hostStatus,
    hostError,
    hostLabel,
    contactHint,
    setFilters,
    resetFilters,
    setIntent,
    selectPerson,
    loadDiscover,
    loadProfile,
    leaveProfile,
    beginHost,
    askHost,
    stopHost,
    leaveHost,
    tryContact,
    applyThenExplain,
    reset
  }
})
