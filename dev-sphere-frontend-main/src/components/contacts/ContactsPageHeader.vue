<script setup lang="ts">
import AppIcon from '../ui/AppIcon.vue'
import AppButton from '../ui/AppButton.vue'
import { useContactStore } from '../../stores/contactStore'

defineEmits<{
  openAdd: []
  openGroup: []
}>()

const contacts = useContactStore()
</script>

<template>
  <header class="page-header">
    <div class="titles">
      <h1>联系人</h1>
      <p>和重要的人保持联系，也认识新的朋友</p>
    </div>
    <div class="header-search">
      <AppIcon name="search" :size="17" />
      <input
        v-model="contacts.searchQuery"
        type="search"
        placeholder="搜索联系人、群聊或标签"
        aria-label="搜索联系人"
      />
      <button
        v-if="contacts.searchQuery"
        type="button"
        class="clear-btn"
        aria-label="清空搜索"
        @click="contacts.clearSearch()"
      >
        <AppIcon name="close" :size="14" />
      </button>
    </div>
    <div class="header-actions">
      <AppButton
        class="header-btn header-btn--secondary"
        size="sm"
        variant="secondary"
        @click="$emit('openAdd')"
      >
        <AppIcon name="user-plus" :size="16" />
        添加联系人
      </AppButton>
      <AppButton class="header-btn" size="sm" @click="$emit('openGroup')">
        <AppIcon name="users" :size="16" />
        发起群聊
      </AppButton>
    </div>
  </header>
</template>

<style scoped>
.page-header {
  display: grid;
  grid-template-columns: minmax(220px, 0.9fr) minmax(300px, 460px) auto;
  align-items: center;
  gap: 24px;
  min-height: 96px;
  padding: 18px 24px;
  border-bottom: 1px solid var(--ds-color-border);
  background: #fff;
  flex-shrink: 0;
}

.titles {
  min-width: 0;
}

.titles h1 {
  margin: 0;
  font-size: 26px;
  font-weight: 700;
  color: var(--ds-color-ink);
  letter-spacing: -0.02em;
}

.titles p {
  margin: 5px 0 0;
  font-size: 13px;
  color: var(--ds-color-muted);
}

.header-search {
  display: flex;
  align-items: center;
  gap: 9px;
  justify-self: center;
  width: 100%;
  max-width: 460px;
  min-width: 0;
  height: 42px;
  padding: 0 13px;
  border: 1px solid #e6ebf2;
  border-radius: 10px;
  background: #f7f9fc;
  color: #9aa3af;
  transition: border-color 120ms ease, background 120ms ease, box-shadow 120ms ease;
}

.header-search:focus-within {
  border-color: #c4d8f5;
  background: #fff;
  box-shadow: 0 0 0 3px rgba(37, 99, 235, 0.07);
}

.header-search input {
  flex: 1;
  min-width: 0;
  border: 0;
  background: transparent;
  outline: none;
  font: inherit;
  font-size: 13px;
  color: var(--ds-color-ink);
}

.header-search input::placeholder {
  color: #9aa3af;
}

.clear-btn {
  border: 0;
  background: transparent;
  color: var(--ds-color-muted);
  cursor: pointer;
  display: grid;
  place-items: center;
  padding: 2px;
}

.header-actions {
  display: flex;
  gap: 10px;
  flex-shrink: 0;
}

.page-header .header-btn {
  height: 38px;
  padding: 0 16px;
  border-radius: 8px;
  font-size: 13px;
  font-weight: 500;
}

.page-header .header-btn--secondary {
  border-color: #cfe0f7;
  color: var(--ds-color-accent-strong);
}

.header-btn--secondary:hover {
  border-color: #b7d1f3;
  background: #f6f9ff;
}

.header-btn:hover {
  filter: brightness(0.97);
}

.header-btn:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: 2px;
}

.header-search :deep(.app-icon),
.header-btn :deep(.app-icon) {
  background: transparent;
  color: currentColor;
}

@media (max-width: 1180px) {
  .page-header {
    grid-template-columns: 1fr auto;
    gap: 12px 16px;
    min-height: 0;
    padding: 16px;
  }

  .header-search {
    grid-column: 1 / -1;
    order: 3;
    max-width: none;
  }
}

@media (max-width: 900px) {
  .page-header {
    grid-template-columns: 1fr;
    padding: 14px 14px 12px;
  }

  .header-actions {
    justify-content: flex-start;
  }

  .header-search {
    order: 2;
  }

  .titles h1 {
    font-size: 24px;
  }
}
</style>
