<script setup lang="ts">
import { computed } from 'vue'
import AppAvatar from '../ui/AppAvatar.vue'
import type { ContactRow } from '../../features/contacts/types'
import { useContactStore } from '../../stores/contactStore'

const props = defineProps<{
  contact: ContactRow
  selected?: boolean
}>()

const emit = defineEmits<{
  select: [uid: string]
}>()

const contacts = useContactStore()

/** Local tags first (user-authored), then profile tags, deduped, max 2. */
const tags = computed(() => {
  const seen = new Set<string>()
  const out: { label: string; local: boolean }[] = []
  for (const label of contacts.tagsOf(props.contact.uid)) {
    if (seen.has(label)) continue
    seen.add(label)
    out.push({ label, local: true })
  }
  for (const label of props.contact.tags ?? []) {
    if (seen.has(label)) continue
    seen.add(label)
    out.push({ label, local: false })
  }
  return out.slice(0, 2)
})

const timeLabel = computed(() => contacts.formatRecentTime(props.contact.lastContactAt))
</script>

<template>
  <button
    type="button"
    class="contact-row"
    :class="{ selected }"
    role="option"
    :aria-selected="selected ? 'true' : 'false'"
    @click="emit('select', contact.uid)"
  >
    <span class="avatar-wrap">
      <AppAvatar :name="contact.name" :src="contact.avatar" :size="40" round />
      <span
        v-if="contact.online === true"
        class="online-dot"
        title="在线"
        aria-label="在线"
      />
    </span>

    <strong class="name">{{ contact.name }}</strong>
    <span v-if="contact.bio" class="bio">{{ contact.bio }}</span>

    <span class="trail">
      <span v-if="tags.length" class="tags">
        <span
          v-for="tag in tags"
          :key="tag.label"
          class="tag"
          :class="{ 'tag--local': tag.local }"
        >{{ tag.label }}</span>
      </span>
      <span v-if="timeLabel" class="time">{{ timeLabel }}</span>
    </span>
  </button>
</template>

<style scoped>
.contact-row {
  display: grid;
  grid-template-columns: 40px minmax(0, 1fr) auto;
  grid-template-rows: auto auto;
  align-items: center;
  align-content: center;
  column-gap: 12px;
  row-gap: 2px;
  width: 100%;
  min-height: 64px;
  border: 0;
  border-radius: 8px;
  padding: 8px 12px;
  background: transparent;
  text-align: left;
  cursor: pointer;
  color: inherit;
  transition: background 110ms ease;
}

.contact-row:hover {
  background: #f5f8fc;
}

.contact-row.selected {
  background: #e9f1ff;
}

.contact-row:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: -2px;
}

.avatar-wrap {
  position: relative;
  grid-row: 1 / span 2;
  flex-shrink: 0;
  align-self: center;
}

.online-dot {
  position: absolute;
  right: -1px;
  bottom: -1px;
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--ds-color-success);
  border: 2px solid #fff;
}

.name {
  grid-column: 2;
  grid-row: 1;
  align-self: end;
  min-width: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--ds-color-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.bio {
  grid-column: 2;
  grid-row: 2;
  align-self: start;
  min-width: 0;
  font-size: 12.5px;
  line-height: 1.4;
  color: #8b93a1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.trail {
  grid-column: 3;
  grid-row: 1 / span 2;
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
  min-width: 0;
}

.tags {
  display: flex;
  gap: 6px;
  flex-shrink: 0;
}

.tag {
  padding: 2px 7px;
  border-radius: 6px;
  background: #f1f3f6;
  color: #7d848f;
  font-size: 11px;
  line-height: 1.5;
  white-space: nowrap;
}

/* Local tags are user-authored, so they read with the brand accent. */
.tag--local {
  background: #edf4ff;
  color: var(--ds-color-accent-strong, #2766c9);
}

.time {
  flex-shrink: 0;
  font-size: 11px;
  color: #9aa3af;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

@media (max-width: 1280px) {
  .tag:nth-child(n + 2) {
    display: none;
  }
}

@media (max-width: 480px) {
  .tags {
    display: none;
  }
}
</style>
