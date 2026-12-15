<script setup lang="ts">
withDefaults(
  defineProps<{
    title?: string
    subtitle?: string
    showTabs?: boolean
  }>(),
  {
    title: '登录 DevSphere',
    subtitle: '欢迎回来，继续你的连接与灵感',
    showTabs: true
  }
)
</script>

<template>
  <section class="auth-card">
    <div class="auth-brand-mark" aria-hidden="true">D</div>
    <h1 class="auth-card-title">{{ title }}</h1>
    <p class="auth-card-subtitle">{{ subtitle }}</p>

    <div v-if="showTabs" class="auth-tabs" role="tablist" aria-label="登录方式">
      <button type="button" class="auth-tab is-active" role="tab" aria-selected="true">
        密码登录
      </button>
      <button
        type="button"
        class="auth-tab"
        role="tab"
        aria-selected="false"
        disabled
        aria-disabled="true"
        title="验证码登录暂未开放"
      >
        验证码登录
        <span class="auth-tab-badge">暂未开放</span>
      </button>
    </div>

    <slot />

    <hr class="auth-divider" />
    <p class="auth-legal">
      登录即表示你同意
      <button type="button" disabled title="用户协议暂未开放">《用户协议》</button>
      和
      <button type="button" disabled title="隐私政策暂未开放">《隐私政策》</button>
    </p>
    <slot name="after-legal" />
  </section>
</template>
