import type {
  ConversationDto,
  MessageDto,
  NoticeDto,
  FriendGroupDto,
  GroupDetailDto,
  GroupMemberDto
} from '../../shared/contracts'
import {
  FIXTURE_CONTACT_AVATARS,
  FIXTURE_EXTRA_FRIENDS,
  resolveFixtureAvatar
} from '../features/contacts/fixtureProfiles'

export const FIXTURE_SELF = {
  id: '10001',
  displayName: '周然',
  avatarUrl: FIXTURE_CONTACT_AVATARS['10001'] ?? ''
}

export const FIXTURE_ROOM_FRONTEND: ConversationDto = {
  id: '20001',
  type: 1,
  activeTime: '2026-11-27T10:20:00+08:00',
  content: '我先看一下代码。',
  roomName: '前端开发组',
  avatar: '',
  userId: '0',
  unreadNum: 0,
  memberCount: 12
}

export const FIXTURE_CONVERSATIONS: ConversationDto[] = [
  FIXTURE_ROOM_FRONTEND,
  {
    id: '20002',
    type: 1,
    activeTime: '2026-11-27T09:50:00+08:00',
    content: '交互稿已更新',
    roomName: '产品设计讨论',
    avatar: '',
    userId: '0',
    unreadNum: 2,
    memberCount: 8
  },
  {
    id: '20003',
    type: 2,
    activeTime: '2026-11-27T10:24:00+08:00',
    content: '分页边界再确认下',
    roomName: '林予',
    avatar: resolveFixtureAvatar('10002'),
    userId: '10002',
    unreadNum: 1
  },
  {
    id: '20004',
    type: 2,
    activeTime: '2026-11-26T18:00:00+08:00',
    content: '文件上传超时了',
    roomName: '陈默',
    avatar: resolveFixtureAvatar('10003'),
    userId: '10003',
    unreadNum: 0
  },
  {
    id: '20005',
    type: 1,
    activeTime: '2026-11-26T16:00:00+08:00',
    content: '接口清单已对齐',
    roomName: '后端开发组',
    avatar: '',
    userId: '0',
    unreadNum: 0,
    memberCount: 15
  },
  {
    id: '20006',
    type: 1,
    activeTime: '2026-11-25T14:00:00+08:00',
    content: '用例评审纪要',
    roomName: '测试协作组',
    avatar: '',
    userId: '0',
    unreadNum: 3,
    memberCount: 9
  },
  {
    id: '20007',
    type: 1,
    activeTime: '2026-11-24T11:00:00+08:00',
    content: '本周排期已同步',
    roomName: '设计协同组',
    avatar: '',
    userId: '0',
    unreadNum: 0,
    memberCount: 6
  },
  {
    id: '20030',
    type: 1,
    activeTime: '2026-11-23T10:00:00+08:00',
    content: '街拍集合点确认',
    roomName: '周末街拍小队',
    avatar: '',
    userId: '0',
    unreadNum: 0,
    memberCount: 5
  },
  {
    id: '20031',
    type: 1,
    activeTime: '2026-11-22T09:00:00+08:00',
    content: '器材清单',
    roomName: '摄影器材交流',
    avatar: '',
    userId: '0',
    unreadNum: 0,
    memberCount: 11
  },
  {
    id: '20032',
    type: 1,
    activeTime: '2026-11-21T08:00:00+08:00',
    content: '活动报名截止提醒',
    roomName: '同城活动群',
    avatar: '',
    userId: '0',
    unreadNum: 1,
    memberCount: 28
  },
  {
    id: '20033',
    type: 1,
    activeTime: '2026-11-20T20:00:00+08:00',
    content: '周报复盘',
    roomName: '产品周会',
    avatar: '',
    userId: '0',
    unreadNum: 0,
    memberCount: 9
  }
]

const CORE_FRIENDS = [
  { uid: '10002', name: '林予', roomId: '20003' },
  { uid: '10003', name: '陈默', roomId: '20004' },
  { uid: '10004', name: '顾言', roomId: '20034' },
  { uid: '10005', name: '许澄', roomId: '20035' },
  { uid: '10006', name: '苏禾', roomId: '20036' },
  { uid: '10007', name: '叶舟', roomId: '20037' }
]

export const FIXTURE_FRIENDS: FriendGroupDto[] = [
  {
    type: 1,
    typeName: '我的好友',
    content: [
      ...CORE_FRIENDS.map((f) => ({
        uid: f.uid,
        name: f.name,
        avatar: resolveFixtureAvatar(f.uid),
        roomId: f.roomId
      })),
      ...FIXTURE_EXTRA_FRIENDS.map((f) => ({
        uid: f.uid,
        name: f.name,
        avatar: resolveFixtureAvatar(f.uid),
        roomId: f.roomId
      }))
    ]
  }
]

export const FIXTURE_MESSAGES_FRONTEND: MessageDto[] = [
  {
    fromUser: { uid: '10002', username: '林予', avatar: resolveFixtureAvatar('10002') },
    message: {
      id: '30001',
      sendTime: '2026-11-27T10:00:00+08:00',
      content: '分页逻辑我改了一版，历史加载失败时不要把 hasMore 置 false。',
      type: 1
    },
    roomId: '20001'
  },
  {
    fromUser: { uid: '10003', username: '陈默', avatar: resolveFixtureAvatar('10003') },
    message: {
      id: '30002',
      sendTime: '2026-11-27T10:05:00+08:00',
      content: '边界处理也一起补一下，切房间旧请求不能写入新房间。',
      type: 1
    },
    roomId: '20001'
  },
  {
    fromUser: { uid: '10002', username: '林予', avatar: resolveFixtureAvatar('10002') },
    message: {
      id: '30003',
      sendTime: '2026-11-27T10:08:00+08:00',
      content:
        '```typescript\nasync function loadHistory(roomId: string, cursor?: string) {\n  if (loading) return\n  // keep cursor on failure\n}\n```',
      type: 1
    },
    roomId: '20001'
  },
  {
    fromUser: { uid: '10003', username: '陈默', avatar: resolveFixtureAvatar('10003') },
    message: {
      id: '30004',
      sendTime: '2026-11-27T10:12:00+08:00',
      content: JSON.stringify({
        v: 1,
        kind: 'file',
        url: 'fixture://files/im-desktop-spec.pdf',
        name: 'IM 桌面端交互说明.pdf',
        size: 2_400_000,
        mime: 'application/pdf'
      }),
      type: 6
    },
    roomId: '20001'
  },
  {
    fromUser: { uid: '10001', username: '周然', avatar: resolveFixtureAvatar('10001') },
    message: {
      id: '30005',
      sendTime: '2026-11-27T10:20:00+08:00',
      content: '我先看一下代码。',
      type: 1
    },
    roomId: '20001',
    tempId: 'fixture-self-1'
  }
]

export const FIXTURE_GROUP_DETAIL: GroupDetailDto = {
  roomId: '20001',
  name: '前端开发组',
  avatar: '',
  ownerId: '10002',
  memberCount: 12
}

export const FIXTURE_GROUP_MEMBERS: GroupMemberDto[] = [
  { uid: '10002', username: '林予', avatar: resolveFixtureAvatar('10002'), isOwner: 1 },
  { uid: '10003', username: '陈默', avatar: resolveFixtureAvatar('10003'), isOwner: 0 },
  { uid: '10001', username: '周然', avatar: resolveFixtureAvatar('10001'), isOwner: 0 }
]

export const FIXTURE_NOTICES: NoticeDto[] = [
  {
    id: 'n1',
    noticeType: 3,
    title: '好友申请',
    content: '测试同学想添加你为好友',
    readTarget: 0,
    processResult: '0',
    fromUserId: '10090',
    fromUserName: '测试同学'
  },
  {
    id: 'n2',
    noticeType: 3,
    title: '好友申请',
    content: '阿南想添加你为好友',
    readTarget: 0,
    processResult: '0',
    fromUserId: '10091',
    fromUserName: '阿南'
  },
  {
    id: 'n3',
    noticeType: 3,
    title: '好友申请',
    content: '江屿想添加你为好友',
    readTarget: 0,
    processResult: '0',
    fromUserId: '10092',
    fromUserName: '江屿'
  }
]

export const FIXTURE_TOPIC = {
  title: '本周进展 · AI 摘要',
  summary: '消息与文件模块推进中，待确认事项 3 项。'
}
