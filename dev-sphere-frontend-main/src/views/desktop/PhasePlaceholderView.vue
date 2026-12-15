<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import type { ShellVariant } from '../../../shared/contracts'
import { DESIGN_REFERENCES } from '../../assets/design-manifest'

const route = useRoute()

const pageTitle = computed(() => String(route.meta.pageTitle ?? '占位页'))
const variant = computed(() => (route.meta.shellVariant as ShellVariant | undefined) ?? 'im-v5')
const reference = computed(() =>
  DESIGN_REFERENCES.find((item) => item.shellVariant === variant.value)
)
</script>

<template>
  <section class="phase-placeholder">
    <p class="eyebrow">Phase A Shell</p>
    <h1>{{ pageTitle }}</h1>
    <dl class="meta">
      <div>
        <dt>当前路由</dt>
        <dd><code>{{ route.fullPath }}</code></dd>
      </div>
      <div>
        <dt>Shell Variant</dt>
        <dd><code>{{ variant }}</code></dd>
      </div>
      <div v-if="reference">
        <dt>设计参考</dt>
        <dd>{{ reference.id }} · {{ reference.title }}（reference-only）</dd>
      </div>
    </dl>
    <div class="placeholder-block" aria-hidden="true">
      <span>布局边界占位</span>
      <span>不使用设计图整图填充</span>
    </div>
    <p class="note">阶段 A 外壳已就绪，业务功能待后续阶段实现。</p>
  </section>
</template>
