import { defineStore } from 'pinia'
import { ref } from 'vue'
import { toErrorMessage, type RoomId, type UserId } from '../../shared/contracts'
import { getPlatform } from '../platform'
import { toIdString } from '../../shared/codec'

export interface GroupDetail {
  roomId: RoomId
  name: string
  avatar: string
  ownerId: UserId
  memberCount: number
}

export interface GroupMember {
  uid: UserId
  username: string
  avatar: string
  isOwner: boolean
}

export const useGroupStore = defineStore('desktop-group', () => {
  const detail = ref<GroupDetail | null>(null)
  const members = ref<GroupMember[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)

  async function loadGroup(roomId: RoomId): Promise<void> {
    loading.value = true
    error.value = null
    try {
      const [d, m] = await Promise.all([
        getPlatform().api.invoke('groups.detail', { roomId }),
        getPlatform().api.invoke('groups.members', { roomId })
      ])
      detail.value = {
        roomId: toIdString(d.roomId),
        name: d.name,
        avatar: d.avatar,
        ownerId: toIdString(d.ownerId),
        memberCount: d.memberCount
      }
      members.value = m.map((item) => ({
        uid: toIdString(item.uid),
        username: item.username,
        avatar: item.avatar,
        isOwner: Number(item.isOwner) === 1
      }))
    } catch (err) {
      error.value = toErrorMessage(err)
    } finally {
      loading.value = false
    }
  }

  async function createGroup(name: string, userIds: UserId[]): Promise<RoomId> {
    const result = await getPlatform().api.invoke('groups.create', { name, userIds })
    return toIdString(result.roomId)
  }

  async function rename(roomId: RoomId, name: string): Promise<void> {
    await getPlatform().api.invoke('groups.update', { roomId, name })
    if (detail.value?.roomId === roomId) {
      detail.value = { ...detail.value, name }
    }
  }

  async function invite(roomId: RoomId, userIds: UserId[]): Promise<void> {
    await getPlatform().api.invoke('groups.invite', { roomId, userIds })
    await loadGroup(roomId)
  }

  async function kick(roomId: RoomId, uid: UserId): Promise<void> {
    await getPlatform().api.invoke('groups.kick', { roomId, uid })
    await loadGroup(roomId)
  }

  async function quit(roomId: RoomId): Promise<void> {
    await getPlatform().api.invoke('groups.quit', { roomId })
    if (detail.value?.roomId === roomId) {
      detail.value = null
      members.value = []
    }
  }

  function reset(): void {
    detail.value = null
    members.value = []
    error.value = null
  }

  return {
    detail,
    members,
    loading,
    error,
    loadGroup,
    createGroup,
    rename,
    invite,
    kick,
    quit,
    reset
  }
})
