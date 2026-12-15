<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { DiscoveryPerson } from '../../features/social/types'
import AppAvatar from '../ui/AppAvatar.vue'

const props = defineProps<{
  people: DiscoveryPerson[]
  selectedUserId: string | null
  mode: 'map' | 'list'
}>()

const emit = defineEmits<{
  select: [userId: string]
  'update:mode': [mode: 'map' | 'list']
}>()

const zoom = ref(1)
const others = computed(() => props.people.filter((p) => !p.node.isSelf))
const selfNode = computed(() => props.people.find((p) => p.node.isSelf) ?? props.people[0])
const selected = computed(() => props.people.find((p) => p.userId === props.selectedUserId))

function selectAt(index: number): void {
  const list = others.value
  if (!list.length) return
  const next = list[(index + list.length) % list.length]
  if (!next) return
  emit('select', next.userId)
}

function onKey(event: KeyboardEvent): void {
  const ids = others.value.map((p) => p.userId)
  const i = ids.indexOf(props.selectedUserId ?? '')
  if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
    event.preventDefault()
    selectAt(i + 1)
  } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
    event.preventDefault()
    selectAt(i - 1)
  } else if (event.key === 'Enter' && props.selectedUserId) {
    emit('select', props.selectedUserId)
  } else if (event.key === '+' || event.key === '=') {
    zoom.value = Math.min(1.6, zoom.value + 0.1)
  } else if (event.key === '-') {
    zoom.value = Math.max(0.7, zoom.value - 0.1)
  }
}

watch(
  () => props.people.map((p) => p.userId).join(','),
  () => {
    zoom.value = 1
  }
)
</script>

<template>
  <section class="starmap" aria-label="人物星图">
    <div class="starmap__bar">
      <h2>围绕这次计划，发现同频的人</h2>
      <div class="toggles">
        <button type="button" :aria-pressed="mode === 'map'" :class="{ on: mode === 'map' }" @click="emit('update:mode', 'map')">
          星图
        </button>
        <button type="button" :aria-pressed="mode === 'list'" :class="{ on: mode === 'list' }" @click="emit('update:mode', 'list')">
          列表
        </button>
      </div>
    </div>

    <div
      v-if="mode === 'map'"
      class="canvas"
      tabindex="0"
      role="application"
      aria-label="星图，可用方向键选择人物"
      @keydown="onKey"
    >
      <svg viewBox="0 0 960 520" class="svg" :style="{ transform: `scale(${zoom})` }">
        <defs>
          <radialGradient id="glow" cx="50%" cy="50%" r="50%">
            <stop offset="0%" stop-color="#d9e8ff" />
            <stop offset="100%" stop-color="#f4f7fb" />
          </radialGradient>
          <pattern
            v-for="person in people"
            :id="`avatar-${person.userId}`"
            :key="person.userId"
            width="1"
            height="1"
            viewBox="0 0 44 44"
          >
            <image :href="person.avatarUrl" width="44" height="44" preserveAspectRatio="xMidYMid slice" />
          </pattern>
        </defs>
        <rect width="960" height="520" fill="url(#glow)" rx="18" />
        <g v-if="selfNode && selected && !selected.node.isSelf">
          <line
            :x1="selfNode.node.x"
            :y1="selfNode.node.y"
            :x2="selected.node.x"
            :y2="selected.node.y"
            stroke="#367be8"
            stroke-width="2"
          />
        </g>
        <g v-for="person in people" :key="person.userId">
          <circle
            v-if="person.userId === selectedUserId"
            :cx="person.node.x"
            :cy="person.node.y"
            :r="person.node.isSelf ? 34 : 28"
            fill="none"
            stroke="#367be8"
            stroke-width="3"
          />
          <circle
            :cx="person.node.x"
            :cy="person.node.y"
            :r="person.node.isSelf ? 28 : 22"
            :fill="`url(#avatar-${person.userId})`"
            :stroke="person.userId === selectedUserId ? '#2766c9' : '#c5d3e6'"
            stroke-width="2"
            class="node"
            :tabindex="person.node.isSelf ? -1 : 0"
            role="button"
            :aria-label="person.name"
            :aria-pressed="person.userId === selectedUserId"
            @click="emit('select', person.userId)"
            @keydown.enter.prevent="emit('select', person.userId)"
          />
          <text :x="person.node.x" :y="person.node.y + 42" text-anchor="middle" class="label">
            {{ person.name }}
          </text>
          <text :x="person.node.x" :y="person.node.y + 58" text-anchor="middle" class="meta">
            {{ person.node.tags[0] }}
          </text>
        </g>
      </svg>
      <p v-if="selected && selfNode && !selected.node.isSelf" class="edge">都想{{ selected.plan }}</p>
      <div class="zoom">
        <button type="button" aria-label="放大" @click="zoom = Math.min(1.6, zoom + 0.1)">+</button>
        <button type="button" aria-label="缩小" @click="zoom = Math.max(0.7, zoom - 0.1)">−</button>
        <button type="button" aria-label="重置缩放" @click="zoom = 1">重置</button>
      </div>
    </div>

    <ul v-else class="list" aria-label="人物列表">
      <li v-for="person in others" :key="person.userId">
        <button type="button" :class="{ on: person.userId === selectedUserId }" @click="emit('select', person.userId)">
          <AppAvatar :name="person.name" :src="person.avatarUrl" :size="36" />
          <span>
            <strong>{{ person.name }}</strong>
            <small>{{ person.tags.join(' · ') }}</small>
          </span>
        </button>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.starmap {
  display: flex;
  flex-direction: column;
  min-height: 0;
  flex: 1;
}
.starmap__bar {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  align-items: center;
  margin-bottom: 8px;
}
h2 { margin: 0; font-size: 16px; font-weight: 600; }
.toggles, .zoom { display: flex; gap: 6px; }
.toggles button, .zoom button {
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 8px;
  padding: 6px 10px;
  cursor: pointer;
}
.toggles button.on { background: #edf4ff; color: #2766c9; }
.canvas {
  position: relative;
  flex: 1;
  min-height: 360px;
  overflow: hidden;
  border: 1px solid var(--ds-color-border);
  border-radius: 16px;
  background: #f4f7fb;
}
.svg {
  width: 100%;
  height: 100%;
  transform-origin: center;
}
.node { cursor: pointer; }
.label { font-size: 13px; fill: #202a38; }
.meta { font-size: 11px; fill: #657187; }
.edge {
  position: absolute;
  left: 50%;
  top: 46%;
  transform: translate(-20%, -120%);
  margin: 0;
  padding: 4px 8px;
  border-radius: 6px;
  background: #fff;
  border: 1px solid #cfe0f8;
  color: #2766c9;
  font-size: 12px;
  pointer-events: none;
}
.zoom { position: absolute; right: 12px; bottom: 12px; }
.list { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
.list button {
  width: 100%;
  display: flex;
  gap: 10px;
  align-items: center;
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 12px;
  padding: 10px;
  cursor: pointer;
  text-align: left;
}
.list button.on { border-color: #367be8; background: #edf4ff; }
.list small { display: block; color: var(--ds-color-muted); }
</style>
