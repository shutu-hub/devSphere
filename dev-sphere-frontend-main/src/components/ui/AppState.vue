<script setup lang="ts">
withDefaults(
  defineProps<{
    /** Preferred Phase B API */
    status?: 'loading' | 'empty' | 'error' | 'ready'
    title?: string
    description?: string
    /** Phase A alias */
    mode?: 'loading' | 'empty' | 'error' | 'ready'
    message?: string
  }>(),
  {
    status: undefined,
    title: '',
    description: '',
    mode: undefined,
    message: ''
  }
)

const emit = defineEmits<{
  retry: []
}>()
</script>

<template>
  <div
    class="app-state"
    :data-mode="status ?? mode ?? 'ready'"
  >
    <template v-if="(status ?? mode) === 'loading'">
      <p class="title">{{ title || '加载中…' }}</p>
      <p v-if="description" class="desc">{{ description }}</p>
    </template>
    <template v-else-if="(status ?? mode) === 'empty'">
      <p class="title">{{ title || message || '暂无内容' }}</p>
      <p v-if="description" class="desc">{{ description }}</p>
    </template>
    <template v-else-if="(status ?? mode) === 'error'">
      <p class="title">{{ title || '出现错误' }}</p>
      <p class="desc">{{ description || message || '请稍后重试' }}</p>
      <button type="button" @click="emit('retry')">重试</button>
    </template>
    <slot v-else />
  </div>
</template>

<style scoped>
.app-state {
  padding: 16px;
  color: var(--ds-color-muted);
  font-size: 13px;
}

.title {
  margin: 0;
  color: var(--ds-color-ink);
  font-weight: 600;
}

.desc {
  margin: 6px 0 0;
}

button {
  margin-top: 8px;
  border: 1px solid var(--ds-color-border);
  background: var(--ds-color-surface);
  border-radius: 6px;
  padding: 4px 10px;
  cursor: pointer;
}
</style>
