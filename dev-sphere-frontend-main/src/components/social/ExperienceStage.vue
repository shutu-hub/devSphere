<script setup lang="ts">
import type { ExperienceRecord, ExperienceStageId } from '../../features/social/types'
import AppButton from '../ui/AppButton.vue'

defineProps<{
  record: ExperienceRecord
}>()

const emit = defineEmits<{
  join: []
  advance: [stage: ExperienceStageId]
}>()

const stages: { id: ExperienceStageId; label: string }[] = [
  { id: 'photo', label: '选照片' },
  { id: 'story', label: '讲故事' },
  { id: 'chat', label: '聊彼此' }
]
</script>

<template>
  <section class="stage">
    <ol class="steps">
      <li v-for="(item, index) in stages" :key="item.id" :class="{ on: record.stage === item.id }">
        {{ index + 1 }}. {{ item.label }}
      </li>
    </ol>
    <p class="banner">AI 主持提示：不必选最好看的一张，选一张你愿意讲的。双方加入后才会进入共同阶段。</p>
    <div class="cards">
      <article>
        <p class="who">{{ record.self.name }} · {{ record.self.joined ? '已加入' : '未加入' }}</p>
        <img :src="record.self.photoUrl" :alt="record.self.photoCaption" />
        <h3>{{ record.self.photoCaption }}</h3>
        <p>{{ record.self.story }}</p>
      </article>
      <article>
        <p class="who">{{ record.peer.name }} · {{ record.peer.joined ? '已加入' : '未加入' }}</p>
        <img :src="record.peer.photoUrl" :alt="record.peer.photoCaption" />
        <h3>{{ record.peer.photoCaption }}</h3>
        <p>{{ record.peer.story }}</p>
      </article>
    </div>
    <footer>
      <p>{{ record.prompt }}</p>
      <div class="acts">
        <AppButton v-if="!record.self.joined" @click="emit('join')">确认加入</AppButton>
        <AppButton
          :disabled="!record.bothJoined || record.stage === 'chat'"
          @click="emit('advance', record.stage === 'photo' ? 'story' : 'chat')"
        >
          进入下一步
        </AppButton>
      </div>
    </footer>
  </section>
</template>

<style scoped>
.stage { display: flex; flex-direction: column; gap: 14px; min-width: 0; flex: 1; }
.steps { display: flex; gap: 16px; list-style: none; padding: 0; margin: 0; color: var(--ds-color-muted); }
.steps .on { color: #2766c9; font-weight: 650; }
.banner {
  margin: 0;
  padding: 10px 12px;
  background: #edf4ff;
  border-radius: 10px;
  font-size: 13px;
}
.cards { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }
article {
  background: #fff;
  border: 1px solid var(--ds-color-border);
  border-radius: 14px;
  padding: 12px;
}
.who { margin: 0 0 8px; font-size: 12px; color: var(--ds-color-muted); }
img {
  width: 100%;
  aspect-ratio: 16 / 10;
  object-fit: cover;
  border-radius: 10px;
}
h3 { margin: 10px 0 6px; font-size: 15px; }
p { margin: 0; line-height: 1.6; }
footer {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  align-items: center;
  padding: 12px;
  background: #367be8;
  color: #fff;
  border-radius: 12px;
}
.acts { display: flex; gap: 8px; }
@media (max-width: 1280px) {
  .cards { grid-template-columns: 1fr; }
  footer { flex-direction: column; align-items: stretch; }
}
</style>
