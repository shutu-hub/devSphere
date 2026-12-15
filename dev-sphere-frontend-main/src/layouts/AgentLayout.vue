<script setup lang="ts">
withDefaults(
  defineProps<{
    variant?: 'agent-v13' | 'schedule-v14'
  }>(),
  { variant: 'agent-v13' }
)
</script>

<template>
  <div class="agent-layout" :data-agent-variant="variant">
    <aside class="col-sidebar" aria-label="Agent 会话导航">
      <slot name="sidebar" />
    </aside>
    <section class="col-main" aria-label="私人 Agent 对话">
      <slot name="conversation" />
    </section>
    <aside class="col-panel" aria-label="草案或协调面板">
      <slot name="panel" />
    </aside>
  </div>
</template>

<style scoped>
.agent-layout {
  --agent-sidebar-width: 248px;
  --agent-panel-width: 420px;
  display: grid;
  grid-template-columns: var(--agent-sidebar-width) minmax(0, 1fr) var(--agent-panel-width);
  gap: 0;
  height: 100%;
  min-height: 0;
  background: var(--ds-color-bg);
  border: 1px solid var(--ds-color-border);
  border-radius: 16px;
  overflow: hidden;
}

.agent-layout[data-agent-variant='schedule-v14'] {
  --agent-panel-width: 400px;
}

.col-sidebar,
.col-panel,
.col-main {
  min-height: 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
}

.col-sidebar {
  background: #f8fafc;
  border-right: 1px solid var(--ds-color-border);
}

.col-main {
  background: #f5f7fb;
}

.col-panel {
  background: var(--ds-color-surface);
  border-left: 1px solid var(--ds-color-border);
}

@media (max-width: 1600px) {
  .agent-layout {
    --agent-sidebar-width: 228px;
    --agent-panel-width: 380px;
  }
}

@media (max-width: 1440px) {
  .agent-layout {
    --agent-sidebar-width: 210px;
    --agent-panel-width: 340px;
  }
}

@media (max-width: 1280px) {
  .agent-layout {
    grid-template-columns: 200px minmax(0, 1fr);
  }
  .col-panel {
    grid-column: 1 / -1;
    border-left: 0;
    border-top: 1px solid var(--ds-color-border);
    max-height: 42vh;
  }
}
</style>
