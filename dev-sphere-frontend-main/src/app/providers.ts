import type { App } from 'vue'
import type { Pinia } from 'pinia'
import type { Router } from 'vue-router'
import type { PlatformAdapter } from '../platform'

export const PLATFORM_KEY = Symbol('devSphere.platform')

export interface AppProviders {
  platform: PlatformAdapter
  pinia: Pinia
  router: Router
}

export function provideAppServices(app: App, providers: AppProviders): void {
  app.provide(PLATFORM_KEY, providers.platform)
  app.use(providers.pinia)
  app.use(providers.router)
}
