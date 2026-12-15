<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'

defineProps<{
  label: string
  items: Array<{ id: string; label: string; disabled?: boolean }>
}>()

const emit = defineEmits<{
  select: [id: string]
}>()

const open = ref(false)
const root = ref<HTMLElement | null>(null)

function onDocClick(event: MouseEvent): void {
  if (!root.value?.contains(event.target as Node)) open.value = false
}

function onKey(event: KeyboardEvent): void {
  if (event.key === 'Escape') open.value = false
}

onMounted(() => {
  document.addEventListener('click', onDocClick)
  window.addEventListener('keydown', onKey)
})
onUnmounted(() => {
  document.removeEventListener('click', onDocClick)
  window.removeEventListener('keydown', onKey)
})
</script>

<template>
  <div ref="root" class="app-menu">
    <button type="button" @click="open = !open">{{ label }}</button>
    <ul v-if="open" role="menu">
      <li v-for="item in items" :key="item.id">
        <button
          type="button"
          role="menuitem"
          :disabled="item.disabled"
          @click="emit('select', item.id); open = false"
        >
          {{ item.label }}
        </button>
      </li>
    </ul>
  </div>
</template>
