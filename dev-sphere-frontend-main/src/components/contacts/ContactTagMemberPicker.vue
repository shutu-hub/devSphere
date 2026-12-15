<script setup lang="ts">
import { computed, ref } from 'vue'
import AppAvatar from '../ui/AppAvatar.vue'
import AppIcon from '../ui/AppIcon.vue'
import { compareByName } from '../../features/contacts/pinyin'
import { useContactStore } from '../../stores/contactStore'

const props = defineProps<{
  modelValue: readonly string[]
}>()

const emit = defineEmits<{
  'update:modelValue': [value: string[]]
}>()

const contacts = useContactStore()
const query = ref('')

const selected = computed(() => new Set(props.modelValue))

const friends = computed(() => {
  const q = query.value.trim().toLowerCase()
  const list = contacts.enrichedContacts
  const matched = q
    ? list.filter((c) => c.name.toLowerCase().includes(q) || c.uid.toLowerCase().includes(q))
    : list
  return [...matched].sort((a, b) => compareByName(a.name, b.name))
})

function toggle(uid: string): void {
  const next = new Set(props.modelValue)
  if (next.has(uid)) next.delete(uid)
  else next.add(uid)
  emit('update:modelValue', [...next])
}
</script>

<template>
  <div class="picker">
    <label class="picker__search">
      <AppIcon name="search" :size="14" />
      <input v-model="query" type="search" placeholder="搜索好友" />
    </label>
    <ul class="picker__list">
      <li v-for="friend in friends" :key="friend.uid">
        <button
          type="button"
          class="member"
          :class="{ checked: selected.has(friend.uid) }"
          :aria-pressed="selected.has(friend.uid)"
          @click="toggle(friend.uid)"
        >
          <AppAvatar :name="friend.name" :src="friend.avatar" :size="30" round />
          <span class="member__name">{{ friend.name }}</span>
          <span class="member__check">
            <AppIcon v-if="selected.has(friend.uid)" name="check" :size="13" />
          </span>
        </button>
      </li>
      <li v-if="!friends.length" class="picker__empty">
        {{ contacts.enrichedContacts.length ? '没有匹配的好友' : '还没有好友可以加入标签' }}
      </li>
    </ul>
  </div>
</template>

<style scoped>
.picker {
  display: grid;
  gap: 8px;
  min-width: 0;
}

.picker__search {
  display: flex;
  align-items: center;
  gap: 7px;
  height: 32px;
  padding: 0 10px;
  border: 1px solid var(--ds-color-border);
  border-radius: 8px;
  background: #f7f8fa;
  color: #a2a8b1;
}

.picker__search:focus-within {
  border-color: var(--ds-color-accent);
  background: #fff;
}

.picker__search input {
  flex: 1;
  min-width: 0;
  border: 0;
  outline: none;
  background: transparent;
  font-size: 12.5px;
  color: var(--ds-color-ink);
}

.picker__list {
  list-style: none;
  margin: 0;
  padding: 2px;
  max-height: 244px;
  overflow-y: auto;
  display: grid;
  gap: 2px;
  scrollbar-width: thin;
  scrollbar-color: #dde2e9 transparent;
}

.member {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 7px 8px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  text-align: left;
  cursor: pointer;
  transition: background 110ms ease;
}

.member:hover {
  background: #f6f8fb;
}

.member.checked {
  background: #edf4ff;
}

.member__name {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  color: var(--ds-color-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.member__check {
  display: grid;
  place-items: center;
  width: 18px;
  height: 18px;
  border: 1px solid #d5dbe4;
  border-radius: 5px;
  color: #fff;
  background: #fff;
  transition: background 110ms ease, border-color 110ms ease;
}

.member.checked .member__check {
  border-color: var(--ds-color-accent);
  background: var(--ds-color-accent);
}

.picker__empty {
  padding: 16px 8px;
  text-align: center;
  font-size: 12px;
  color: var(--ds-color-muted);
}

.picker :deep(.app-icon) {
  background: transparent;
}
</style>
