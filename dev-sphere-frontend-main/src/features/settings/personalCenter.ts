import type { SessionUser } from '../../../shared/contracts'

/** Design-sample extras used when the session model has no bio/tags yet. */
export const PERSONAL_CENTER_SAMPLE = {
  displayName: '林予',
  username: 'linyu',
  city: '杭州',
  joinedYear: '2026',
  bio: '记录生活，也认真听人讲一件小事。',
  tags: ['摄影', '城市漫步', '独立书店'] as string[]
} as const

export const PERSONAL_CENTER_COPY = {
  title: '个人中心',
  subtitle: '管理你的资料、账号安全与使用偏好',
  previewPublic: '预览公开主页',
  editProfile: '编辑资料',
  changeAvatar: '更换头像',
  uploadingAvatar: '正在上传头像…',
  avatarUpdated: '头像已更新',
  viewPublic: '查看公开主页',
  completion: '资料完成度',
  tabs: {
    overview: '概览',
    profile: '个人资料',
    security: '账号安全',
    notifications: '通知设置'
  },
  profilePanel: {
    title: '个人资料',
    subtitle: '让别人更容易了解你',
    edit: '编辑',
    name: '姓名',
    username: '用户名',
    bio: '个人简介'
  },
  securityPanel: {
    title: '账号安全',
    subtitle: '保护你的登录与会话',
    password: '登录密码',
    passwordValue: '已设置',
    passwordAction: '修改',
    captcha: '图形验证码',
    captchaValue: '登录时启用',
    devices: '登录设备',
    devicesAction: '查看',
    unavailableHint: '验证码登录、记住我与密码找回暂未开放',
    passwordUnavailable: '修改密码暂未开放'
  },
  agentPanel: {
    title: '我的 Agent',
    subtitle: '你的私人助手，帮你整理对话与约时间',
    ready: '已准备',
    open: '打开 Agent',
    createActivity: '创建活动',
    schedule: '协调时间'
  },
  preferences: {
    title: '使用偏好',
    desktopNotify: '桌面通知',
    desktopNotifyHint: '新消息与好友申请',
    sendMessage: '发送消息',
    enterSend: 'Enter 发送',
    ctrlEnterSend: 'Shift + Enter 换行',
    reset: '恢复默认'
  },
  logout: '退出登录',
  footer: 'DevSphere Desktop · 账号设置'
} as const

export type PersonalCenterSection = 'overview' | 'profile' | 'security' | 'notifications'

export interface PersonalCenterProfile {
  id: string
  displayName: string
  username: string
  avatarUrl?: string
  city: string
  joinedYear: string
  bio: string
  tags: string[]
  completion: number
}

export interface PersonalProfileExtras {
  username?: string
  bio?: string
  city?: string
  joinedYear?: string
  tags?: string[]
}

export function sectionFromRoute(raw: unknown): PersonalCenterSection {
  const value = typeof raw === 'string' ? raw : ''
  if (value === 'profile' || value === 'security' || value === 'notifications') return value
  return 'overview'
}

export function routeForSection(section: PersonalCenterSection): string {
  return section === 'overview' ? '/settings' : `/settings/${section}`
}

function slugUsername(name: string): string {
  const ascii = name
    .trim()
    .toLowerCase()
    .replace(/\s+/g, '')
    .replace(/[^a-z0-9_\u4e00-\u9fff]/gi, '')
  return ascii || PERSONAL_CENTER_SAMPLE.username
}

export function computeCompletion(input: {
  displayName?: string
  avatarUrl?: string
  bio?: string
  tags?: string[]
}): number {
  let score = 0
  if (input.displayName?.trim()) score += 28
  if (input.avatarUrl?.trim()) score += 22
  if (input.bio?.trim()) score += 28
  if ((input.tags?.length ?? 0) > 0) score += 22
  return Math.min(100, score)
}

export function buildPersonalCenterProfile(
  user: SessionUser | null | undefined,
  extras: PersonalProfileExtras = {},
  opts?: { useSampleFallbacks?: boolean }
): PersonalCenterProfile {
  const sample = opts?.useSampleFallbacks !== false
  const displayName =
    user?.displayName?.trim() ||
    (sample ? PERSONAL_CENTER_SAMPLE.displayName : '未命名')
  const bio =
    extras.bio !== undefined
      ? extras.bio.trim()
      : sample
        ? PERSONAL_CENTER_SAMPLE.bio
        : ''
  const tags =
    extras.tags !== undefined
      ? [...extras.tags]
      : sample
        ? [...PERSONAL_CENTER_SAMPLE.tags]
        : []
  const username =
    extras.username !== undefined && extras.username.trim()
      ? extras.username.trim()
      : displayName === PERSONAL_CENTER_SAMPLE.displayName
        ? PERSONAL_CENTER_SAMPLE.username
        : slugUsername(displayName)
  const city =
    extras.city !== undefined
      ? extras.city.trim()
      : sample
        ? PERSONAL_CENTER_SAMPLE.city
        : ''
  const joinedYear =
    extras.joinedYear !== undefined
      ? extras.joinedYear.trim()
      : sample
        ? PERSONAL_CENTER_SAMPLE.joinedYear
        : ''

  return {
    id: user?.id ?? '0',
    displayName,
    username,
    avatarUrl: user?.avatarUrl,
    city,
    joinedYear,
    bio,
    tags,
    completion: computeCompletion({
      displayName,
      avatarUrl: user?.avatarUrl,
      bio,
      tags
    })
  }
}
