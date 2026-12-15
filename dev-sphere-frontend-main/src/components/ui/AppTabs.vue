<script setup lang="ts">
defineProps<{
  modelValue: string
  tabs: Array<{ id: string; label: string; disabled?: boolean; count?: number }>
}>()

const emit = defineEmits<{
  'update:modelValue': [id: string]
}>()
</script>

<template>
  <div class="app-tabs" role="tablist">
    <button
      v-for="tab in tabs"
      :key="tab.id"
      type="button"
      role="tab"
      :aria-selected="modelValue === tab.id"
      :disabled="tab.disabled"
      :class="{ active: modelValue === tab.id }"
      @click="emit('update:modelValue', tab.id)"
    >
      {{ tab.label }}
      <span v-if="tab.count != null" class="count">{{ tab.count }}</span>
    </button>
  </div>
</template>
