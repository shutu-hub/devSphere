<script setup lang="ts">
/** Language switch and help center — disabled until real targets exist. */
</script>

<template>
  <footer class="auth-page-footer">
    <button type="button" disabled title="语言切换暂未开放" aria-label="简体中文（暂未开放）">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <circle cx="12" cy="12" r="9" stroke="currentColor" stroke-width="1.6" />
        <path d="M3 12h18M12 3c2.5 2.8 3.8 5.8 3.8 9s-1.3 6.2-3.8 9c-2.5-2.8-3.8-5.8-3.8-9S9.5 5.8 12 3z" stroke="currentColor" stroke-width="1.4" />
      </svg>
      简体中文
      <svg width="10" height="10" viewBox="0 0 12 12" fill="none" aria-hidden="true">
        <path d="M3 4.5L6 7.5L9 4.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
      </svg>
    </button>
    <button type="button" disabled title="帮助中心暂未开放" aria-label="帮助中心（暂未开放）">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <circle cx="12" cy="12" r="9" stroke="currentColor" stroke-width="1.6" />
        <path d="M9.5 9.2a2.5 2.5 0 1 1 3.6 2.2c-.7.4-1.1.9-1.1 1.6V14" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
        <circle cx="12" cy="17" r="1" fill="currentColor" />
      </svg>
      帮助中心
    </button>
  </footer>
</template>
