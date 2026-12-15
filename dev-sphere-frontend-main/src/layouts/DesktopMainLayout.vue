<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import ConnectionBanner from '../components/shell/ConnectionBanner.vue'
import ShellNav from '../components/shell/ShellNav.vue'
import TitleBar from '../components/shell/TitleBar.vue'
import AppToast from '../components/ui/AppToast.vue'
import type { ShellVariant } from '../../shared/contracts'
import { getPlatform } from '../platform'
import { getShellConfig } from '../shell/variants'
import { useUiStore } from '../stores/uiStore'

const route = useRoute()
const ui = useUiStore()
const platform = getPlatform()

const variant = computed<ShellVariant>(
  () => (route.meta.shellVariant as ShellVariant | undefined) ?? 'im-v5'
)
const shell = computed(() => getShellConfig(variant.value))
const pageTitle = computed(() => {
  // Chat has its own in-panel header; repeating "消息 / 会话名" in the title bar
  // only competes with it and wastes vertical space.
  if (route.path.startsWith('/chat')) return ''
  return String(route.meta.pageTitle ?? 'DevSphere')
})
const showFixtureHint = computed(() => platform.kind === 'fixture')
</script>

<template>
  <div class="desktop-shell" :data-variant="variant">
    <TitleBar
      :brand="shell.brandLabel"
      :title="pageTitle"
      :fixture-hint="showFixtureHint"
    />
    <ConnectionBanner :status="ui.connectionStatus" />
    <div class="shell-body">
      <ShellNav :variant="variant" :agent-label="shell.agentLabel" />
      <main
        class="shell-content"
        :style="shell.contentMaxWidth ? { maxWidth: shell.contentMaxWidth } : undefined"
      >
        <RouterView />
      </main>
    </div>
    <AppToast />
  </div>
</template>
