<script setup lang="ts">
import type { DiscoveryFilters, SocialIntent } from '../../features/social/types'
import AppButton from '../ui/AppButton.vue'
import AppIcon from '../ui/AppIcon.vue'

defineProps<{
  modelValue: DiscoveryFilters
  label?: string | null
}>()

const emit = defineEmits<{
  'update:modelValue': [value: DiscoveryFilters]
  reset: []
}>()

const intents: { id: SocialIntent; label: string }[] = [
  { id: 'interest', label: '兴趣交友' },
  { id: 'dating', label: '认真恋爱' },
  { id: 'activity', label: '活动搭子' },
  { id: 'peer', label: '同行交流' }
]

function patch(partial: Partial<DiscoveryFilters>, current: DiscoveryFilters): void {
  emit('update:modelValue', { ...current, ...partial })
}
</script>

<template>
  <section class="filters" aria-label="发现筛选">
    <div class="filters__top">
      <div>
        <p class="eyebrow">从一件想做的事，认识一个人。</p>
        <p v-if="label" class="fixture">{{ label }} · 不是真实推荐</p>
      </div>
      <label class="search">
        <AppIcon name="search" :size="16" />
        <span class="sr-only">搜索人物或计划</span>
        <input
          :value="modelValue.query"
          type="search"
          placeholder="搜索人物、话题或活动"
          @input="patch({ query: ($event.target as HTMLInputElement).value }, modelValue)"
        />
      </label>
    </div>
    <div class="intents" role="tablist" aria-label="交友意图">
      <button
        v-for="item in intents"
        :key="item.id"
        type="button"
        role="tab"
        :aria-selected="modelValue.intent === item.id"
        :class="{ active: modelValue.intent === item.id }"
        @click="patch({ intent: item.id }, modelValue)"
      >
        {{ item.label }}
      </button>
    </div>
    <div class="intent-bar">
      <p>
        当前想做：<strong>{{ modelValue.plan }}</strong>
        · {{ modelValue.city }} · {{ modelValue.time }} · {{ modelValue.preference }}
      </p>
      <AppButton variant="ghost" size="sm" @click="emit('reset')">清除筛选</AppButton>
    </div>
  </section>
</template>

<style scoped>
.filters__top {
  display: flex;
  justify-content: space-between;
  gap: 16px;
  align-items: flex-end;
}
.eyebrow {
  margin: 0;
  font-size: 20px;
  font-weight: 650;
  letter-spacing: -0.4px;
  color: var(--ds-color-ink);
}
.fixture {
  margin: 6px 0 0;
  color: #8a5a00;
  font-size: 12px;
}
.search {
  display: flex;
  align-items: center;
  gap: 8px;
  width: min(380px, 100%);
  padding: 8px 12px;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  background: #fff;
  color: var(--ds-color-muted);
}
.search input {
  border: 0;
  outline: none;
  width: 100%;
  background: transparent;
}
.intents {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 16px;
}
.intents button {
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 999px;
  padding: 8px 14px;
  cursor: pointer;
  color: var(--ds-color-ink);
}
.intents button.active {
  background: #edf4ff;
  border-color: #367be8;
  color: #2766c9;
}
.intent-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 10px;
  background: #eef4ff;
  font-size: 13px;
}
.intent-bar p { margin: 0; }
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
}
@media (max-width: 1280px) {
  .filters__top { flex-direction: column; align-items: stretch; }
  .search { width: 100%; }
}
</style>
