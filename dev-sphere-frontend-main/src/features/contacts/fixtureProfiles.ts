import type { ContactProfileExtras, ContactTagDef } from './types'
import { FIXTURE_DISCOVERY_PEOPLE } from '../social/fixtureData'

const A = '/design-assets/social'

/** Avatar map aligned with social discovery people. */
export const FIXTURE_CONTACT_AVATARS: Record<string, string> = {
  '10001': `${A}/avatar-zhou.svg`,
  '10002': `${A}/avatar-linyu.svg`,
  '10003': `${A}/avatar-chen.svg`,
  '10004': `${A}/avatar-gu.svg`,
  '10005': `${A}/avatar-xu.svg`,
  '10006': `${A}/avatar-su.svg`,
  '10007': `${A}/avatar-ye.svg`,
  '10008': `${A}/avatar-chen.svg`,
  '10009': `${A}/avatar-xu.svg`,
  '10010': `${A}/avatar-su.svg`,
  '10011': `${A}/avatar-gu.svg`,
  '10012': `${A}/avatar-ye.svg`,
  '10013': `${A}/avatar-linyu.svg`,
  '10014': `${A}/avatar-zhou.svg`,
  '10015': `${A}/avatar-chen.svg`,
  '10016': `${A}/avatar-xu.svg`,
  '10017': `${A}/avatar-su.svg`,
  '10018': `${A}/avatar-gu.svg`,
  '10019': `${A}/avatar-ye.svg`,
  '10020': `${A}/avatar-linyu.svg`,
  '10021': `${A}/avatar-zhou.svg`,
  '10022': `${A}/avatar-chen.svg`,
  '10023': `${A}/avatar-xu.svg`,
  '10024': `${A}/avatar-su.svg`,
  '10025': `${A}/avatar-gu.svg`
}

const PROFILE_EXTRAS: Record<string, ContactProfileExtras> = {
  '10002': {
    bio: '喜欢拍下日常里被忽略的小事',
    age: 27,
    city: '杭州',
    online: true,
    tags: ['胶片摄影', '城市漫步'],
    interests: ['摄影', '旅行', '咖啡'],
    mutualFriendIds: ['10003', '10006', '10004'],
    lastContactAt: '2026-12-07T10:24:00+08:00',
    interactions: [
      {
        id: 'i1',
        dateLabel: '10月28日',
        title: '一起分享了照片',
        quote: '「那天下午的光很好，我们都没说话。」'
      },
      {
        id: 'i2',
        dateLabel: '10月26日',
        title: '讨论周末街拍计划'
      }
    ]
  },
  '10003': {
    bio: '产品经理 · 关注体验细节',
    age: 29,
    city: '杭州',
    online: false,
    tags: ['产品', '体验设计'],
    interests: ['产品', '摄影'],
    mutualFriendIds: ['10002', '10004'],
    lastContactAt: '2026-12-06T18:00:00+08:00',
    interactions: [
      { id: 'i1', dateLabel: '12月6日', title: '对齐了接口清单' }
    ]
  },
  '10006': {
    bio: '旅行与阅读之间',
    age: 28,
    city: '杭州',
    online: true,
    tags: ['旅行', '阅读'],
    interests: ['旅行', '咖啡'],
    mutualFriendIds: ['10002', '10005'],
    lastContactAt: '2026-12-05T21:10:00+08:00'
  },
  '10004': {
    bio: 'AI 与效率工具',
    age: 31,
    city: '杭州',
    online: true,
    tags: ['AI', '效率工具'],
    interests: ['咖啡', '独立书店'],
    mutualFriendIds: ['10002', '10003'],
    lastContactAt: '2026-12-04T16:40:00+08:00'
  },
  '10007': {
    bio: '街拍练习中',
    age: 30,
    city: '杭州',
    tags: ['街拍'],
    interests: ['摄影'],
    lastContactAt: '2026-12-03T11:00:00+08:00'
  },
  '10005': {
    bio: '城市漫步',
    age: 26,
    city: '杭州',
    tags: ['城市漫步'],
    interests: ['旅行'],
    lastContactAt: '2026-12-02T09:30:00+08:00'
  },
  '10001': {
    bio: '想从一件具体的事开始认识人',
    age: 28,
    city: '杭州',
    online: true,
    tags: ['周末街拍'],
    interests: ['摄影', '旅行'],
    lastContactAt: '2026-12-07T08:00:00+08:00'
  }
}

/** Extra filler friends so fixture counts approach design density. */
export const FIXTURE_EXTRA_FRIENDS: Array<{
  uid: string
  name: string
  roomId: string
  bio: string
  tags: string[]
  lastContactAt: string
}> = [
  { uid: '10008', name: '张衡', roomId: '20008', bio: '后端与数据', tags: ['工作伙伴'], lastContactAt: '2026-11-21T10:00:00+08:00' },
  { uid: '10009', name: '王可', roomId: '20009', bio: '同城活动', tags: ['同城'], lastContactAt: '2026-11-20T15:00:00+08:00' },
  { uid: '10010', name: '李清', roomId: '20010', bio: '摄影器材交流', tags: ['摄影'], lastContactAt: '2026-11-19T12:00:00+08:00' },
  { uid: '10011', name: '赵岚', roomId: '20011', bio: '工作搭档', tags: ['工作伙伴'], lastContactAt: '2026-11-18T09:00:00+08:00' },
  { uid: '10012', name: '刘宁', roomId: '20012', bio: '同城咖啡', tags: ['同城'], lastContactAt: '2026-11-17T18:00:00+08:00' },
  { uid: '10013', name: '黄舟', roomId: '20013', bio: '胶片冲洗', tags: ['摄影'], lastContactAt: '2026-11-16T14:00:00+08:00' },
  { uid: '10014', name: '吴桐', roomId: '20014', bio: '项目协作', tags: ['工作伙伴'], lastContactAt: '2026-11-15T11:00:00+08:00' },
  { uid: '10015', name: '郑夏', roomId: '20015', bio: '城市骑行', tags: ['同城'], lastContactAt: '2026-11-14T16:00:00+08:00' },
  { uid: '10016', name: '孙白', roomId: '20016', bio: '镜头分享', tags: ['摄影'], lastContactAt: '2026-11-13T10:00:00+08:00' },
  { uid: '10017', name: '马遥', roomId: '20017', bio: '产品评审', tags: ['工作伙伴'], lastContactAt: '2026-11-12T09:00:00+08:00' },
  { uid: '10018', name: '朱晏', roomId: '20018', bio: '周末市集', tags: ['同城'], lastContactAt: '2026-11-11T20:00:00+08:00' },
  { uid: '10019', name: '胡川', roomId: '20019', bio: '暗房笔记', tags: ['摄影'], lastContactAt: '2026-11-10T13:00:00+08:00' },
  { uid: '10020', name: '郭岚', roomId: '20020', bio: '联调支持', tags: ['工作伙伴'], lastContactAt: '2026-11-09T17:00:00+08:00' },
  { uid: '10021', name: '何舟', roomId: '20021', bio: '同城徒步', tags: ['同城'], lastContactAt: '2026-11-08T08:00:00+08:00' },
  { uid: '10022', name: '高峰', roomId: '20022', bio: '构图练习', tags: ['摄影'], lastContactAt: '2026-11-07T19:00:00+08:00' },
  { uid: '10023', name: '罗青', roomId: '20023', bio: '文档协作', tags: ['工作伙伴'], lastContactAt: '2026-11-06T15:00:00+08:00' },
  { uid: '10024', name: '梁溪', roomId: '20024', bio: '摄影社', tags: ['摄影'], lastContactAt: '2026-11-05T12:00:00+08:00' },
  { uid: '10025', name: '宋安', roomId: '20025', bio: '同城展览', tags: ['同城'], lastContactAt: '2026-11-04T10:00:00+08:00' }
]

for (const extra of FIXTURE_EXTRA_FRIENDS) {
  PROFILE_EXTRAS[extra.uid] = {
    bio: extra.bio,
    tags: extra.tags,
    city: '杭州',
    lastContactAt: extra.lastContactAt
  }
}

/** Seed discovery bios for people already in FIXTURE_DISCOVERY_PEOPLE. */
for (const person of FIXTURE_DISCOVERY_PEOPLE) {
  if (PROFILE_EXTRAS[person.userId]) continue
  PROFILE_EXTRAS[person.userId] = {
    bio: person.bio,
    age: person.age,
    city: person.city,
    tags: person.tags,
    interests: person.tags.slice(0, 3)
  }
}

export const FIXTURE_DEFAULT_STARRED = ['10002', '10003', '10006', '10004', '10007']

export const FIXTURE_DEFAULT_TAGS: ContactTagDef[] = [
  {
    id: 'photography',
    label: '摄影',
    memberIds: ['10002', '10003', '10006', '10007', '10010', '10013', '10016', '10019']
  },
  {
    id: 'local',
    label: '同城',
    memberIds: ['10002', '10009', '10012', '10015', '10018', '10021']
  },
  {
    id: 'work',
    label: '工作伙伴',
    memberIds: ['10003', '10004', '10008', '10011', '10014', '10017', '10020', '10022', '10023', '10008']
  }
]

export function getFixtureProfileExtras(uid: string): ContactProfileExtras | undefined {
  const base = PROFILE_EXTRAS[uid]
  if (!base) return undefined
  return {
    ...base,
    tags: base.tags ? [...base.tags] : undefined,
    interests: base.interests ? [...base.interests] : undefined,
    mutualFriendIds: base.mutualFriendIds ? [...base.mutualFriendIds] : undefined,
    interactions: base.interactions ? base.interactions.map((i) => ({ ...i })) : undefined
  }
}

export function resolveFixtureAvatar(uid: string, fallback = ''): string {
  return FIXTURE_CONTACT_AVATARS[uid] ?? fallback
}
