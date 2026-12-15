<script setup lang="ts">
import { computed } from 'vue'
import AppIcon from '../ui/AppIcon.vue'
import ContactTagSection from './ContactTagSection.vue'
import type { ContactCategoryId } from '../../features/contacts/types'
import { useContactStore } from '../../stores/contactStore'

const contacts = useContactStore()

const categories = computed(() => {
  const counts = contacts.categoryCounts
  return [
    { id: 'new' as const, label: '新的朋友', count: counts.new, icon: 'user-plus' as const },
    { id: 'friends' as const, label: '我的好友', count: counts.friends, icon: 'contacts' as const },
    { id: 'starred' as const, label: '特别关心', count: counts.starred, icon: 'heart' as const },
    { id: 'groups' as const, label: '群聊', count: counts.groups, icon: 'users' as const }
  ]
})

function select(id: ContactCategoryId): void {
  contacts.setCategory(id)
}
</script>

<template>
  <aside class="category-rail" aria-label="联系人分组">
    <div class="category-list">
      <button
        v-for="item in categories"
        :key="item.id"
        type="button"
        class="category-item"
        :class="{ active: contacts.category === item.id }"
        :aria-current="contacts.category === item.id ? 'true' : undefined"
        @click="select(item.id)"
      >
        <span class="category-icon">
          <AppIcon :name="item.icon" :size="18" />
        </span>
        <span class="category-label">{{ item.label }}</span>
        <span class="category-count">{{ item.count }}</span>
      </button>
    </div>

    <ContactTagSection />
  </aside>
</template>

<style scoped>
.category-rail {
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: var(--ds-contacts-category-width);
  flex-shrink: 0;
  min-height: 0;
  overflow: auto;
  padding: 14px 10px 18px;
  border-right: 1px solid var(--ds-color-border);
  background: #fff;
  scrollbar-width: thin;
  scrollbar-color: #dde2e9 transparent;
}

.category-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.category-item {
  display: grid;
  grid-template-columns: 26px minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 42px;
  border: 0;
  border-radius: 9px;
  padding: 9px 12px;
  background: transparent;
  color: #3d444d;
  cursor: pointer;
  text-align: left;
  transition: background 110ms ease, color 110ms ease;
}

.category-item:hover {
  background: #f4f7fb;
}

.category-item.active {
  background: #e9f1ff;
  color: var(--ds-color-accent-strong);
  font-weight: 600;
}

.category-item:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: 1px;
}

.category-icon {
  display: grid;
  place-items: center;
  color: #4d7cf3;
}

.category-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14px;
}

.category-count {
  font-size: 12px;
  color: #8b93a1;
  font-variant-numeric: tabular-nums;
}

.category-item.active .category-count {
  color: var(--ds-color-accent-strong);
}

.category-rail :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

@media (max-width: 900px) {
  .category-rail {
    flex-direction: row;
    width: 100%;
    overflow-x: auto;
    overflow-y: hidden;
    padding: 8px 10px;
    border-right: 0;
    border-bottom: 1px solid #eef1f5;
    gap: 2px;
  }

  .category-list {
    flex-direction: row;
    flex-wrap: nowrap;
    gap: 2px;
  }

  .category-item {
    width: auto;
    flex-shrink: 0;
    grid-template-columns: 20px auto auto;
    min-height: 36px;
    padding: 6px 10px;
    gap: 6px;
  }

  .category-item .category-label {
    font-size: 13px;
  }

  .category-icon :deep(.app-icon) {
    width: 16px;
    height: 16px;
  }
}
</style>
