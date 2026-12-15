import { getPlatform } from '../platform'
import { asUserId } from '../features/social/mappers'
import type {
  Capability,
  ContactAccess,
  DiscoveryPerson,
  ExperienceRecord,
  ExperienceStageId,
  HostReply,
  ProfileHint,
  PublicProfile
} from '../features/social/types'
import {
  FIXTURE_DISCOVERY_PEOPLE,
  FIXTURE_EXPERIENCES,
  FIXTURE_PUBLIC_PROFILES,
  cloneExperience,
  resolveHostReply
} from '../features/social/fixtureData'

export const FIXTURE_LABEL = '演示数据'

function fixtureCap<T>(data: T): Capability<T> {
  return { status: 'fixture', data, label: FIXTURE_LABEL }
}

function unsupported<T>(reason: string): Capability<T> {
  return { status: 'unsupported', reason }
}

function unavailable<T>(reason: string): Capability<T> {
  return { status: 'unavailable', reason }
}

function isFixture(): boolean {
  return getPlatform().kind === 'fixture'
}

export async function discoverPeople(): Promise<Capability<DiscoveryPerson[]>> {
  if (!isFixture()) {
    return unsupported('推荐与发现服务尚未接入，无法返回真实人物列表。')
  }
  return fixtureCap(FIXTURE_DISCOVERY_PEOPLE.map((p) => ({ ...p, node: { ...p.node } })))
}

export async function getPublicProfile(
  userId: string,
  selfId: string,
  hint?: ProfileHint
): Promise<Capability<PublicProfile>> {
  const id = asUserId(userId)
  if (!id) return unavailable('用户不存在')
  if (!isFixture()) {
    return loadRealProfile(id, selfId, hint)
  }
  const found = FIXTURE_PUBLIC_PROFILES[id]
  if (!found) return unavailable('未找到该用户的公开资料')
  return fixtureCap({ ...found, isSelf: id === selfId })
}

function emptyProfile(userId: string, isSelf: boolean): PublicProfile {
  return {
    userId,
    name: '',
    age: 0,
    city: '',
    bio: '',
    tags: [],
    avatarUrl: '',
    coverUrl: '',
    photos: [],
    stories: [],
    qa: [],
    interests: [],
    audio: { durationLabel: '', available: false },
    plan: '',
    fragmentCount: 0,
    isSelf
  }
}

/**
 * Real IM accounts have no curated social profile yet, so the page is built from
 * the auth user detail and falls back to the friend list / caller hints when that
 * is unavailable.
 */
async function loadRealProfile(
  userId: string,
  selfId: string,
  hint?: ProfileHint
): Promise<Capability<PublicProfile>> {
  const base = emptyProfile(userId, userId === selfId)
  const hintName = hint?.name?.trim() || ''
  const hintAvatar = hint?.avatar?.trim() || ''
  try {
    const { user } = await getPlatform().api.invoke('users.profile', { userId })
    const avatar = user.avatarUrl || hintAvatar
    return {
      status: 'available',
      data: {
        ...base,
        name: user.displayName || user.username || hintName || userId,
        avatarUrl: avatar,
        coverUrl: avatar,
        username: user.username,
        gender: user.gender
      }
    }
  } catch {
    // Auth detail unavailable (older backend) — try the friend list below.
  }
  try {
    const groups = await getPlatform().api.invoke('contacts.list', {})
    for (const group of Array.isArray(groups) ? groups : []) {
      for (const friend of group.content ?? []) {
        if (asUserId(friend.uid) !== userId) continue
        const avatar = friend.avatar || hintAvatar
        return {
          status: 'available',
          data: {
            ...base,
            name: friend.name || hintName || userId,
            avatarUrl: avatar,
            coverUrl: avatar
          }
        }
      }
    }
  } catch {
    // Ignore: the caller renders the unavailable state.
  }
  if (hintName || hintAvatar) {
    return {
      status: 'available',
      data: { ...base, name: hintName || userId, avatarUrl: hintAvatar, coverUrl: hintAvatar }
    }
  }
  return unavailable('未找到该用户')
}

export async function contactPerson(userId: string): Promise<Capability<ContactAccess>> {
  const id = asUserId(userId)
  if (!id) return unavailable('无效用户')
  try {
    const groups = await getPlatform().api.invoke('contacts.list', {})
    for (const group of Array.isArray(groups) ? groups : []) {
      for (const friend of group.content ?? []) {
        const uid = asUserId(friend.uid)
        if (uid !== id) continue
        const roomId = asUserId(friend.roomId)
        if (!roomId) {
          return unavailable('已是好友，但会话尚未建立，无法打开真人聊天。')
        }
        return { status: 'available', data: { userId: uid, roomId } }
      }
    }
    return unavailable('需要先成为好友后才能联系本人。')
  } catch {
    return unavailable('无法确认好友权限，请稍后重试。')
  }
}

export async function hostChat(
  userId: string,
  prompt: string,
  signal?: AbortSignal
): Promise<Capability<HostReply>> {
  if (signal?.aborted) return unavailable('已停止')
  if (!isFixture()) {
    return unsupported('公开 AI 接待服务尚未接入，不会发送真实请求。')
  }
  const id = asUserId(userId)
  if (!id || !FIXTURE_PUBLIC_PROFILES[id]) return unavailable('没有可接待的公开资料')
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, 180)
    signal?.addEventListener('abort', () => {
      clearTimeout(timer)
      reject(new DOMException('aborted', 'AbortError'))
    })
  }).catch((err: unknown) => {
    if (err instanceof DOMException && err.name === 'AbortError') return
    throw err
  })
  if (signal?.aborted) return unavailable('已停止')
  const reply = resolveHostReply(id, prompt)
  if (!reply) return unavailable('该用户没有可演示的公开回答')
  return fixtureCap(reply)
}

export async function getExperience(experienceId: string): Promise<Capability<ExperienceRecord>> {
  if (!isFixture()) return unsupported('共同体验服务尚未接入。')
  const found = FIXTURE_EXPERIENCES[experienceId]
  if (!found) return unavailable('未找到该体验')
  return fixtureCap(cloneExperience(found))
}

export async function joinExperience(
  experienceId: string,
  role: 'self'
): Promise<Capability<ExperienceRecord>> {
  void role
  if (!isFixture()) return unsupported('共同体验服务尚未接入，无法确认加入。')
  const found = FIXTURE_EXPERIENCES[experienceId]
  if (!found) return unavailable('未找到该体验')
  const next = cloneExperience(found)
  next.self.joined = true
  next.bothJoined = next.self.joined && next.peer.joined
  FIXTURE_EXPERIENCES[experienceId] = next
  return fixtureCap(cloneExperience(next))
}

export async function advanceExperience(
  experienceId: string,
  toStage: ExperienceStageId
): Promise<Capability<ExperienceRecord>> {
  if (!isFixture()) return unsupported('共同体验服务尚未接入，阶段不能本地推进。')
  const found = FIXTURE_EXPERIENCES[experienceId]
  if (!found) return unavailable('未找到该体验')
  if (!(found.self.joined && found.peer.joined)) {
    return unavailable('需双方都加入后，服务才会确认进入下一阶段。')
  }
  const order: ExperienceStageId[] = ['photo', 'story', 'chat']
  const cur = order.indexOf(found.stage)
  const nextIdx = order.indexOf(toStage)
  if (nextIdx !== cur + 1) {
    return unavailable('服务拒绝了该阶段转换。')
  }
  const next = cloneExperience(found)
  next.stage = toStage
  FIXTURE_EXPERIENCES[experienceId] = next
  return fixtureCap(cloneExperience(next))
}
