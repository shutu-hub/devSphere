<script setup lang="ts">
import DesktopCallModal from './components/call/DesktopCallModal.vue'
</script>

<template>
  <RouterView />
  <!-- Mounted at the root so incoming calls surface on every route. -->
  <DesktopCallModal />
</template>
