/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Browser preview / fixture only. Never put credentials in VITE_* vars. */
  readonly VITE_DESKTOP_PLATFORM?: 'electron' | 'web' | 'fixture'
  /** Browser preview proxy target hints (non-secret). */
  readonly VITE_DEV_API_PROXY?: string
  readonly VITE_DEV_WS_PROXY?: string
  /** Override the web build's call API prefix (default /devSphere/im/v1). */
  readonly VITE_CALL_HTTP_PREFIX?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}

// 这段代码告诉 TypeScript：所有以 .vue 结尾的文件都是 Vue 组件
declare module '*.vue' {
  import type { DefineComponent } from 'vue'
  const component: DefineComponent<{}, {}, any>
  export default component
}

declare module 'vue3-puzzle-vcode' {
  import { DefineComponent } from 'vue'
  const Vcode: DefineComponent<{}, {}, any>
  export default Vcode
}