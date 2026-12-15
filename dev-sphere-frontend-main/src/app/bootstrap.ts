import { createApp, type App as VueApp } from 'vue'
import { createPinia, type Pinia } from 'pinia'
import type { Router } from 'vue-router'
import AppDesktop from '../App.desktop.vue'
import { getPlatform, type PlatformAdapter } from '../platform'
import { createDesktopRouter } from '../router/desktop'
import { startImRuntime, stopImRuntime } from '../features/im/imRuntime'
import { useSessionStore } from '../stores/sessionStore'
import { useUiZoomStore } from '../stores/uiZoomStore'
import { useUiStore } from '../stores/uiStore'
import { provideAppServices } from './providers'
import { watch } from 'vue'

export interface DesktopBootstrap {
  app: VueApp
  platform: PlatformAdapter
  pinia: Pinia
  router: Router
  dispose: () => void
}

export async function bootstrapDesktopApp(
  mountSelector = '#app'
): Promise<DesktopBootstrap> {
  const platform = getPlatform()
  const pinia = createPinia()
  const app = createApp(AppDesktop)
  const router = createDesktopRouter()

  provideAppServices(app, { platform, pinia, router })

  const session = useSessionStore(pinia)
  const ui = useUiStore(pinia)
  const uiZoom = useUiZoomStore(pinia)

  // Apply the persisted global zoom before the first paint of the shell.
  await uiZoom.init()

  try {
    const runtime = await platform.getRuntimeInfo()
    ui.setConnectionStatus(runtime.connectionStatus)
  } catch {
    ui.setConnectionStatus(platform.kind === 'fixture' ? 'fixture' : 'unsupported')
  }

  try {
    await session.restore()
  } catch {
    // Guard + login page handle restore failures.
  }

  const stopWatch = watch(
    () => session.snapshot.status,
    async (status, prev) => {
      if (status === 'authenticated') {
        await startImRuntime()
        return
      }
      await stopImRuntime()
      // Device revoke / SESSION_EXPIRED: force leave authenticated routes.
      if (prev === 'authenticated' && router.currentRoute.value.meta.requiresAuth) {
        await router.replace({
          path: '/login',
          query: { reason: 'session_expired' }
        })
      }
    },
    { immediate: true }
  )

  await router.isReady()
  app.mount(mountSelector)

  const dispose = (): void => {
    stopWatch()
    void stopImRuntime()
    uiZoom.dispose()
    session.dispose()
    app.unmount()
  }

  return { app, platform, pinia, router, dispose }
}
