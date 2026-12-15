import type {
  DiscoveryPerson,
  ExperienceRecord,
  HostReply,
  PublicProfile
} from './types'

const A = '/design-assets/social'

export const FIXTURE_SOCIAL_SELF_ID = '10001'

export function cloneExperience(record: ExperienceRecord): ExperienceRecord {
  return {
    ...record,
    self: { ...record.self },
    peer: { ...record.peer }
  }
}

export const FIXTURE_DISCOVERY_PEOPLE: DiscoveryPerson[] = [
  {
    userId: '10001',
    name: '周然',
    age: 28,
    city: '杭州',
    bio: '想从一件具体的事开始认识人。',
    tags: ['周末街拍'],
    avatarUrl: `${A}/avatar-zhou.svg`,
    photoUrl: `${A}/portrait-zhou.svg`,
    reason: '这是你自己',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: null,
    node: { userId: '10001', name: '周然', tags: ['周末街拍'], x: 460, y: 250, isSelf: true }
  },
  {
    userId: '10002',
    name: '林予',
    age: 27,
    city: '杭州',
    bio: '喜欢拍日常里被忽略的小东西。',
    tags: ['胶片摄影', '城市漫步'],
    avatarUrl: `${A}/avatar-linyu.svg`,
    photoUrl: `${A}/portrait-linyu.svg`,
    reason: '你们都想周末街拍，也都更喜欢慢慢认识。',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: 'exp-weekend-photo',
    node: { userId: '10002', name: '林予', tags: ['胶片摄影', '城市漫步'], x: 700, y: 210 }
  },
  {
    userId: '10003',
    name: '陈默',
    age: 29,
    city: '杭州',
    bio: '胶片和夜路。',
    tags: ['胶片摄影', '城市漫步'],
    avatarUrl: `${A}/avatar-chen.svg`,
    photoUrl: `${A}/portrait-chen.svg`,
    reason: '共同兴趣：胶片与城市漫步。',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: 'exp-one-sided',
    node: { userId: '10003', name: '陈默', tags: ['胶片摄影', '城市漫步'], x: 250, y: 140 }
  },
  {
    userId: '10004',
    name: '顾言',
    age: 31,
    city: '杭州',
    bio: '独立书店和慢走。',
    tags: ['独立书店', '城市漫步'],
    avatarUrl: `${A}/avatar-gu.svg`,
    photoUrl: `${A}/portrait-gu.svg`,
    reason: '都喜欢把周末走慢一点。',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: null,
    node: { userId: '10004', name: '顾言', tags: ['独立书店', '城市漫步'], x: 220, y: 340 }
  },
  {
    userId: '10005',
    name: '许澄',
    age: 26,
    city: '杭州',
    bio: '城市漫步。',
    tags: ['城市漫步'],
    avatarUrl: `${A}/avatar-xu.svg`,
    photoUrl: `${A}/portrait-xu.svg`,
    reason: '计划接近：在城里慢慢走。',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: null,
    node: { userId: '10005', name: '许澄', tags: ['城市漫步'], x: 780, y: 360 }
  },
  {
    userId: '10006',
    name: '苏禾',
    age: 28,
    city: '杭州',
    bio: '胶片和书店。',
    tags: ['胶片摄影', '独立书店'],
    avatarUrl: `${A}/avatar-su.svg`,
    photoUrl: `${A}/portrait-su.svg`,
    reason: '兴趣相邻：胶片与书店。',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: null,
    node: { userId: '10006', name: '苏禾', tags: ['胶片摄影', '独立书店'], x: 520, y: 80 }
  },
  {
    userId: '10007',
    name: '叶舟',
    age: 30,
    city: '杭州',
    bio: '街拍练习。',
    tags: ['街拍'],
    avatarUrl: `${A}/avatar-ye.svg`,
    photoUrl: `${A}/portrait-ye.svg`,
    reason: '同样在练街拍。',
    plan: '周末街拍',
    intent: 'interest',
    experienceId: null,
    node: { userId: '10007', name: '叶舟', tags: ['街拍'], x: 620, y: 430 }
  }
]

function baseProfile(person: DiscoveryPerson, extra: Partial<PublicProfile>): PublicProfile {
  return {
    userId: person.userId,
    name: person.name,
    age: person.age,
    city: person.city,
    bio: person.bio,
    tags: person.tags,
    avatarUrl: person.avatarUrl,
    coverUrl: person.photoUrl,
    photos: [
      { id: `${person.userId}-p1`, url: `${A}/photo-alley.svg`, caption: '下雨后，绕了一点远路' },
      { id: `${person.userId}-p2`, url: `${A}/photo-lake.svg`, caption: '那天下午，什么也没安排' }
    ],
    stories: [
      {
        id: `${person.userId}-s1`,
        title: '最近想做的事',
        body: person.plan === '周末街拍'
          ? '想去老街走走，拍一些不是专门去找的瞬间。两三个人，不赶，累了就坐进小店。'
          : person.bio,
        source: '周末笔记'
      },
      {
        id: `${person.userId}-s2`,
        title: `${person.name}的生活片段`,
        body: '我喜欢没有太多安排的下午。有时带着相机走很远，有时只是坐在小店里，看街上的人来人往。',
        source: '周末笔记'
      }
    ],
    qa: [
      {
        id: `${person.userId}-q1`,
        question: '为什么开始摄影？',
        answer: '下班路上的光总是很快消失，想把那种普通但安静的时刻留下来。'
      }
    ],
    interests: person.tags,
    audio: { durationLabel: '00:18', available: false },
    plan: person.plan,
    fragmentCount: 6,
    isSelf: person.userId === FIXTURE_SOCIAL_SELF_ID,
    ...extra
  }
}

export const FIXTURE_PUBLIC_PROFILES: Record<string, PublicProfile> = Object.fromEntries(
  FIXTURE_DISCOVERY_PEOPLE.map((p) => [p.userId, baseProfile(p, {})])
)

export const FIXTURE_HOST_TOPICS = [
  { id: 'photo-start', label: '摄影的开始' },
  { id: 'weekend', label: '喜欢的周末' },
  { id: 'city', label: '城市里的小地方' }
]

/** Per-target-user host replies so one person's scripts never answer for another. */
export const FIXTURE_HOST_REPLIES: Record<string, Record<string, HostReply>> = {
  '10002': {
    摄影: {
      text: '她说开始拍照，是因为想留下下班路上的那一点光。不是为了拍得更好看，只是不想让普通的时刻马上消失。',
      citations: [{ label: '来自：摄影的开始', storyId: '10002-q1' }],
      followUps: ['还有哪些摄影故事？', '她喜欢拍什么？']
    },
    周末: {
      text: '她喜欢睡到自然醒，吃点好吃的，再带着相机慢慢走。不一定要去远的地方。',
      citations: [{ label: '来自：她的生活问答', storyId: '10002-s2' }],
      followUps: ['她通常一个人出门吗？', '有没有常去的小店？']
    },
    default: {
      text: '我是林予的公开 AI 接待，只能根据她授权公开的故事来回答，不是她本人正在回复。',
      citations: [{ label: '来自：公开资料说明' }],
      followUps: ['为什么开始摄影？', '她喜欢怎样的周末？']
    }
  },
  '10003': {
    摄影: {
      text: '陈默更常拍夜路和胶片颗粒，公开故事里很少谈路边那一点光。',
      citations: [{ label: '来自：陈默的公开资料' }],
      followUps: ['他喜欢什么胶片？', '夜路一般怎么拍？']
    },
    default: {
      text: '我是陈默的公开 AI 接待，只能根据他授权公开的故事回答。',
      citations: [{ label: '来自：公开资料说明' }],
      followUps: ['胶片和夜路？', '城市漫步去哪？']
    }
  }
}

const photoExp = (id: string, peerJoined: boolean, stage: ExperienceRecord['stage']): ExperienceRecord => {
  const peer = FIXTURE_DISCOVERY_PEOPLE.find((p) => p.userId === '10002')!
  const self = FIXTURE_DISCOVERY_PEOPLE.find((p) => p.userId === '10001')!
  return {
    id,
    title: '用一张照片认识彼此',
    prompt: '如果有一个完全属于自己的下午，你会去哪里？',
    stage,
    bothJoined: peerJoined,
    continueRoomId: peerJoined ? '20003' : null,
    self: {
      userId: self.userId,
      name: self.name,
      avatarUrl: self.avatarUrl,
      joined: true,
      photoUrl: `${A}/photo-alley.svg`,
      photoCaption: '下雨后，绕了一点远路',
      story: '巷子很安静，雨停之后地面还反着光。',
      audioLabel: '00:18'
    },
    peer: {
      userId: peer.userId,
      name: peer.name,
      avatarUrl: peer.avatarUrl,
      joined: peerJoined,
      photoUrl: `${A}/photo-lake.svg`,
      photoCaption: '那天下午，什么也没安排',
      story: '风从湖面过来，树荫把长椅切成两半。',
      audioLabel: '00:24'
    }
  }
}

export const FIXTURE_EXPERIENCES: Record<string, ExperienceRecord> = {
  'exp-weekend-photo': photoExp('exp-weekend-photo', true, 'story'),
  'exp-one-sided': photoExp('exp-one-sided', false, 'photo')
}

export const FIXTURE_EXPERIENCE_CHAT: { senderId: string; text: string }[] = [
  { senderId: '10002', text: '我喜欢你雨后的巷子，像电影里的一帧。' },
  { senderId: '10001', text: '你这张也很舒服。你平时会一个人出去拍照吗？' },
  { senderId: '10002', text: '会，走慢一点更容易看见小细节。' }
]

const experienceSnapshot = JSON.parse(JSON.stringify(FIXTURE_EXPERIENCES)) as Record<string, ExperienceRecord>

export function resetSocialFixtures(): void {
  for (const [id, value] of Object.entries(experienceSnapshot)) {
    FIXTURE_EXPERIENCES[id] = cloneExperience(value)
  }
}

export function resolveHostReply(userId: string, prompt: string): HostReply | null {
  const byUser = FIXTURE_HOST_REPLIES[userId]
  if (!byUser) return null
  const key =
    Object.keys(byUser)
      .filter((k) => k !== 'default')
      .find((k) => prompt.includes(k)) ?? 'default'
  return byUser[key] ?? byUser.default ?? null
}
