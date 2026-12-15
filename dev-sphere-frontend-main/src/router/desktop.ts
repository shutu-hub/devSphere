import {
  createRouter,
  createWebHashHistory,
  type RouteRecordRaw,
  type Router
} from 'vue-router'
import type { ShellVariant } from '../../shared/contracts'
import DesktopMainLayout from '../layouts/DesktopMainLayout.vue'
import { useSessionStore } from '../stores/sessionStore'
import LoginView from '../views/desktop/LoginView.vue'
import PhasePlaceholderView from '../views/desktop/PhasePlaceholderView.vue'
import DesktopChatView from '../views/desktop/DesktopChatView.vue'
import ContactsView from '../views/ContactsView.vue'
import NotificationsView from '../views/NotificationsView.vue'
import SettingsView from '../views/SettingsView.vue'
import DiscoveryView from '../views/DiscoveryView.vue'
import PublicProfileView from '../views/PublicProfileView.vue'
import PublicHostView from '../views/PublicHostView.vue'
import ExperienceView from '../views/ExperienceView.vue'
import AgentWorkbenchView from '../views/AgentWorkbenchView.vue'
import AgentScheduleView from '../views/AgentScheduleView.vue'

export type DesktopRouteMeta = {
  shellVariant?: ShellVariant
  requiresAuth: boolean
  pageTitle: string
}

declare module 'vue-router' {
  interface RouteMeta extends DesktopRouteMeta {}
}

const placeholder = PhasePlaceholderView
const DEFAULT_POST_LOGIN = '/chat'

const mainChildren: RouteRecordRaw[] = [
  {
    path: 'chat/:roomId?',
    name: 'chat',
    component: DesktopChatView,
    meta: { shellVariant: 'im-v5', requiresAuth: true, pageTitle: '消息' }
  },
  {
    path: 'contacts',
    name: 'contacts',
    component: ContactsView,
    meta: { shellVariant: 'contacts-v1', requiresAuth: true, pageTitle: '联系人' }
  },
  {
    path: 'notifications',
    name: 'notifications',
    component: NotificationsView,
    meta: { shellVariant: 'im-v5', requiresAuth: true, pageTitle: '通知' }
  },
  {
    path: 'discover',
    name: 'discover',
    component: DiscoveryView,
    meta: { shellVariant: 'discovery-v9', requiresAuth: true, pageTitle: '发现星图' }
  },
  {
    path: 'people/:userId',
    name: 'people',
    component: PublicProfileView,
    meta: { shellVariant: 'profile-v7', requiresAuth: true, pageTitle: '公开主页' }
  },
  {
    path: 'people/:userId/host',
    name: 'people-host',
    component: PublicHostView,
    meta: { shellVariant: 'host-v7', requiresAuth: true, pageTitle: '公开 AI 接待' }
  },
  {
    path: 'experiences/:experienceId',
    name: 'experiences',
    component: ExperienceView,
    meta: { shellVariant: 'experience-v6', requiresAuth: true, pageTitle: '共同体验' }
  },
  {
    path: 'agent/:threadId?',
    name: 'agent',
    component: AgentWorkbenchView,
    meta: { shellVariant: 'agent-v13', requiresAuth: true, pageTitle: '私人 Agent' }
  },
  {
    path: 'activities',
    name: 'activities',
    component: placeholder,
    meta: { shellVariant: 'activity-v10', requiresAuth: true, pageTitle: '活动空间' }
  },
  {
    path: 'activities/:activityId',
    name: 'activity-detail',
    component: placeholder,
    meta: { shellVariant: 'activity-v10', requiresAuth: true, pageTitle: '活动详情' }
  },
  {
    path: 'agent/:threadId/schedule/:activityId',
    name: 'agent-schedule',
    component: AgentScheduleView,
    meta: { shellVariant: 'schedule-v14', requiresAuth: true, pageTitle: '时间协调' }
  },
  {
    path: 'settings/:section?',
    name: 'settings',
    component: SettingsView,
    meta: { shellVariant: 'im-v5', requiresAuth: true, pageTitle: '个人中心' }
  }
]

/**
 * Accept only in-app registered routes. Reject external URLs, //, backslash
 * variants, unknown paths, and /login self-loops.
 */
export function resolveSafeRedirect(
  redirect: unknown,
  router: Router,
  fallback: string = DEFAULT_POST_LOGIN
): string {
  if (typeof redirect !== 'string') return fallback
  const raw = redirect.trim()
  if (!raw.startsWith('/') || raw.startsWith('//') || raw.includes('\\')) return fallback
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(raw)) return fallback
  if (raw === '/login' || raw.startsWith('/login/') || raw.startsWith('/login?') || raw.startsWith('/login#')) {
    return fallback
  }

  const resolved = router.resolve(raw)
  if (!resolved.matched.length) return fallback
  if (resolved.name === 'login') return fallback
  const isCatchAll = resolved.matched.some((record) =>
    record.path.includes(':pathMatch') || record.path === '/:pathMatch(.*)*'
  )
  if (isCatchAll) return fallback
  return resolved.fullPath || fallback
}

export function createDesktopRouter(): Router {
  const router = createRouter({
    history: createWebHashHistory(),
    routes: [
      {
        path: '/login',
        name: 'login',
        component: LoginView,
        meta: { requiresAuth: false, pageTitle: '登录' }
      },
      {
        path: '/',
        component: DesktopMainLayout,
        meta: { requiresAuth: true, pageTitle: 'DevSphere' },
        children: [
          { path: '', redirect: '/chat' },
          ...mainChildren
        ]
      },
      {
        path: '/:pathMatch(.*)*',
        redirect: '/chat'
      }
    ]
  })

  router.beforeEach(async (to) => {
    const session = useSessionStore()
    if (!session.ready) {
      try {
        await session.restore()
      } catch {
        // restore errors surface on login; allow guard to continue
      }
    }

    const requiresAuth = to.matched.some((record) => record.meta.requiresAuth)
    if (requiresAuth && session.snapshot.status !== 'authenticated') {
      return { path: '/login', query: { redirect: to.fullPath } }
    }
    if (to.path === '/login' && session.snapshot.status === 'authenticated') {
      return resolveSafeRedirect(to.query.redirect, router)
    }
    return true
  })

  return router
}

export function mapPathToShellVariant(path: string): ShellVariant {
  if (path.startsWith('/contacts')) return 'contacts-v1'
  if (path.startsWith('/discover')) return 'discovery-v9'
  if (/^\/people\/[^/]+\/host/.test(path)) return 'host-v7'
  if (path.startsWith('/people/')) return 'profile-v7'
  if (path.startsWith('/experiences/')) return 'experience-v6'
  if (/^\/agent\/[^/]+\/schedule\//.test(path)) return 'schedule-v14'
  if (path.startsWith('/agent')) return 'agent-v13'
  if (path.startsWith('/activities')) return 'activity-v10'
  return 'im-v5'
}
