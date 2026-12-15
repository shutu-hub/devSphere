import type { ShellVariant } from '../../shared/contracts'

export interface DesignReference {
  id: string
  title: string
  imagePath: string
  shellVariant: ShellVariant
  width: number
  height: number
  usage: 'reference-only'
}

const SHOWCASE_DIR = 'output/design-showcase/final-20261123'

export const DESIGN_REFERENCES: DesignReference[] = [
  {
    id: '01',
    title: '即时通讯主界面',
    imagePath: `${SHOWCASE_DIR}/01-im-chat-4k.png`,
    shellVariant: 'im-v5',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '12',
    title: '联系人',
    imagePath: `${SHOWCASE_DIR}/12-contacts-v1-4k.png`,
    shellVariant: 'contacts-v1',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '02',
    title: '发现星图',
    imagePath: `${SHOWCASE_DIR}/02-social-discovery-starmap-v9-4k.png`,
    shellVariant: 'discovery-v9',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '03',
    title: '公开个人主页',
    imagePath: `${SHOWCASE_DIR}/03-personal-profile-v7-4k.png`,
    shellVariant: 'profile-v7',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '04',
    title: '公开 AI 接待',
    imagePath: `${SHOWCASE_DIR}/04-ai-host-v7-4k.png`,
    shellVariant: 'host-v7',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '05',
    title: '共同体验',
    imagePath: `${SHOWCASE_DIR}/04-shared-experience-4k.png`,
    shellVariant: 'experience-v6',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '06',
    title: '私人 Agent 工作台',
    imagePath: `${SHOWCASE_DIR}/06-agent-workbench-polish-v13-4k.png`,
    shellVariant: 'agent-v13',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '07',
    title: '活动空间',
    imagePath: `${SHOWCASE_DIR}/07-activity-workspace-v10-4k.png`,
    shellVariant: 'activity-v10',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '08',
    title: '活动详情',
    imagePath: `${SHOWCASE_DIR}/08-activity-detail-v10-4k.png`,
    shellVariant: 'activity-v10',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  },
  {
    id: '09',
    title: '时间协调',
    imagePath: `${SHOWCASE_DIR}/09-agent-scheduling-v14-4k.png`,
    shellVariant: 'schedule-v14',
    width: 3840,
    height: 2160,
    usage: 'reference-only'
  }
]

export const DESIGN_SHOWCASE_PAGE = `${SHOWCASE_DIR}/index.html`
