<script setup lang="ts">
import { useUiStore } from '../../stores/uiStore'

const ui = useUiStore()
</script>

<template>
  <div class="app-toast-stack" aria-live="polite">
    <div v-for="toast in ui.toasts" :key="toast.id" class="app-toast" :data-tone="toast.tone">
      <span>{{ toast.message }}</span>
      <button type="button" aria-label="关闭提示" @click="ui.dismissToast(toast.id)">×</button>
    </div>
  </div>
</template>
