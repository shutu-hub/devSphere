<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = withDefaults(
  defineProps<{
    name?: string
    src?: string
    size?: number
    /** Circular avatar for contacts / social surfaces. */
    round?: boolean
  }>(),
  { name: '用户', size: 36, round: false }
)

const broken = ref(false)
const initials = computed(() => (props.name || '用').slice(0, 1).toUpperCase())

watch(
  () => props.src,
  () => {
    broken.value = false
  }
)
</script>

<template>
  <span
    class="app-avatar"
    :class="{ 'app-avatar--round': round }"
    :style="{ width: `${size}px`, height: `${size}px`, fontSize: `${Math.max(12, size * 0.38)}px` }"
    :title="name"
  >
    <img
      v-if="src && !broken"
      :src="src"
      :alt="name"
      @error="broken = true"
    />
    <span v-else class="app-avatar__fallback">{{ initials }}</span>
  </span>
</template>

<style scoped>
.app-avatar {
  display: inline-grid;
  place-items: center;
  border-radius: 10px;
  overflow: hidden;
  background: #d9e6fb;
  color: var(--ds-color-accent-strong);
  font-weight: 700;
  flex-shrink: 0;
  line-height: 1;
}

.app-avatar--round {
  border-radius: 999px;
}

.app-avatar img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}

.app-avatar__fallback {
  user-select: none;
}
</style>
