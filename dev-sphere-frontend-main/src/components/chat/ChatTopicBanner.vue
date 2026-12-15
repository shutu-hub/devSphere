<script setup lang="ts">
defineProps<{
  title: string
  summary: string
  unavailable?: boolean
}>()
</script>

<template>
  <div class="topic-banner" data-testid="topic-banner">
    <div class="topic-banner__text">
      <strong>{{ title }}</strong>
      <p>{{ summary }}</p>
    </div>
    <button type="button" class="topic-banner__action" :disabled="unavailable" :title="unavailable ? 'AI 摘要暂未接入' : '展开摘要'">
      {{ unavailable ? 'AI 摘要未接入' : '展开' }}
    </button>
  </div>
</template>

<style scoped>
.topic-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin: 0;
  padding: 10px 18px;
  border-bottom: 1px solid #e8eef7;
  background: #f5f8fd;
  flex-shrink: 0;
}

.topic-banner__text {
  min-width: 0;
}

strong {
  font-size: 13px;
  font-weight: 600;
  color: var(--ds-color-ink);
}

p {
  margin: 2px 0 0;
  color: var(--ds-color-muted);
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.topic-banner__action {
  border: 0;
  background: transparent;
  color: var(--ds-color-accent);
  font-size: 12px;
  cursor: pointer;
  flex-shrink: 0;
  padding: 0;
}

.topic-banner__action:disabled {
  color: #9aa5b5;
  cursor: not-allowed;
}
</style>
