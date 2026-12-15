<script setup lang="ts">
import { ref } from 'vue'
import AppIcon from '../ui/AppIcon.vue'
import ContactTagDialog from './ContactTagDialog.vue'
import { useContactStore } from '../../stores/contactStore'
import { useContactPreferenceStore } from '../../stores/contactPreferenceStore'

const contacts = useContactStore()
const prefs = useContactPreferenceStore()

const dialogOpen = ref(false)
const editingTagId = ref<string | null>(null)
const armDelete = ref(false)

function selectTag(tagId: string): void {
  contacts.setCategory(`tag:${tagId}`)
}

function openTagDialog(tagId: string | null, arm = false): void {
  contacts.tagsExpanded = true
  editingTagId.value = tagId
  armDelete.value = arm
  dialogOpen.value = true
}

function closeTagDialog(): void {
  dialogOpen.value = false
  armDelete.value = false
}
</script>

<template>
  <div class="tags-block">
    <div class="tags-head">
      <button
        type="button"
        class="tags-toggle"
        :aria-expanded="contacts.tagsExpanded"
        @click="contacts.tagsExpanded = !contacts.tagsExpanded"
      >
        <span>标签</span>
        <AppIcon name="chevron-down" :size="16" :class="{ rotated: !contacts.tagsExpanded }" />
      </button>
      <button
        type="button"
        class="tags-add"
        aria-label="新建标签"
        title="新建标签"
        @click.stop="openTagDialog(null)"
      >
        <AppIcon name="plus" :size="14" />
      </button>
    </div>

    <p v-if="prefs.localOnly" class="tags-hint">本机偏好，未跨设备同步</p>

    <div v-if="contacts.tagsExpanded" class="tag-list">
      <div
        v-for="tag in contacts.categoryCounts.tags"
        :key="tag.id"
        class="tag-row"
        :class="{ active: contacts.category === `tag:${tag.id}` }"
      >
        <button
          type="button"
          class="tag-item"
          :class="{ active: contacts.category === `tag:${tag.id}` }"
          :aria-current="contacts.category === `tag:${tag.id}` ? 'true' : undefined"
          @click="selectTag(tag.id)"
        >
          <span class="tag-label">{{ tag.label }}</span>
          <span class="tag-count">{{ tag.count }}</span>
        </button>
        <span class="tag-actions">
          <button
            type="button"
            class="tag-action"
            :aria-label="`编辑标签 ${tag.label}`"
            title="重命名 / 管理成员"
            @click.stop="openTagDialog(tag.id)"
          >
            <AppIcon name="pencil" :size="13" />
          </button>
          <button
            type="button"
            class="tag-action danger"
            :aria-label="`删除标签 ${tag.label}`"
            title="删除标签"
            @click.stop="openTagDialog(tag.id, true)"
          >
            <AppIcon name="trash" :size="13" />
          </button>
        </span>
      </div>

      <template v-if="!contacts.categoryCounts.tags.length">
        <p class="empty-tags">暂无标签</p>
        <button type="button" class="empty-tags__create" @click="openTagDialog(null)">
          新建标签，把好友归类
        </button>
      </template>
    </div>

    <ContactTagDialog
      :open="dialogOpen"
      :tag-id="editingTagId"
      :confirm-delete-on-open="armDelete"
      @close="closeTagDialog"
    />
  </div>
</template>

<style scoped>
.tags-block {
  margin-top: 10px;
  padding-top: 12px;
  border-top: 1px solid #eff2f6;
}

.tags-head {
  display: flex;
  align-items: center;
  gap: 4px;
}

.tags-toggle {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex: 1;
  min-width: 0;
  border: 0;
  background: transparent;
  padding: 6px 10px;
  color: #7b8290;
  font-size: 12.5px;
  font-weight: 600;
  cursor: pointer;
  border-radius: 8px;
}

.tags-toggle:hover {
  background: #f6f8fb;
}

.tags-toggle :deep(.app-icon.rotated) {
  transform: rotate(-90deg);
}

.tags-add {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  flex-shrink: 0;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: #8b93a1;
  cursor: pointer;
  transition: background 120ms ease, color 120ms ease;
}

.tags-add:hover {
  background: #edf4ff;
  color: var(--ds-color-accent-strong);
}

.tags-add:focus-visible,
.tag-action:focus-visible,
.tag-item:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: 1px;
}

.tags-hint {
  margin: 2px 10px 8px;
  font-size: 10.5px;
  line-height: 1.4;
  color: #a0a7b2;
}

.tag-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.tag-row {
  position: relative;
  display: flex;
  align-items: center;
  border-radius: 9px;
}

.tag-item {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 34px;
  padding: 6px 34px 6px 38px;
  border: 0;
  border-radius: 9px;
  background: transparent;
  color: #3d444d;
  font-size: 14px;
  text-align: left;
  cursor: pointer;
  transition: background 110ms ease, color 110ms ease;
}

.tag-item:hover {
  background: #f4f7fb;
}

.tag-item.active {
  background: #e9f1ff;
  color: var(--ds-color-accent-strong);
  font-weight: 600;
}

.tag-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tag-count {
  font-size: 12px;
  color: #8b93a1;
  font-variant-numeric: tabular-nums;
}

.tag-item.active .tag-count {
  color: var(--ds-color-accent-strong);
}

.tag-row:hover .tag-count {
  opacity: 0;
}

.tag-actions {
  position: absolute;
  right: 6px;
  top: 50%;
  transform: translateY(-50%);
  display: flex;
  align-items: center;
  gap: 2px;
  opacity: 0;
  pointer-events: none;
  transition: opacity 120ms ease;
}

.tag-row:hover .tag-actions,
.tag-row:focus-within .tag-actions {
  opacity: 1;
  pointer-events: auto;
}

.tag-action {
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: #7b8290;
  cursor: pointer;
  transition: background 110ms ease, color 110ms ease;
}

.tag-action:hover {
  background: rgb(255 255 255 / 78%);
  color: var(--ds-color-accent-strong);
}

.tag-action.danger:hover {
  color: var(--ds-color-danger);
}

.tag-row.active .tag-action:hover {
  background: #dbe7fb;
}

.empty-tags {
  margin: 8px 10px 0;
  font-size: 12px;
  color: var(--ds-color-muted);
}

.empty-tags__create {
  display: inline-flex;
  align-items: center;
  margin: 2px 10px 8px;
  padding: 3px 0;
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.empty-tags__create:hover {
  text-decoration: underline;
  text-underline-offset: 3px;
}

.tags-block :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

@media (max-width: 900px) {
  .tags-block {
    display: none;
  }
}
</style>
