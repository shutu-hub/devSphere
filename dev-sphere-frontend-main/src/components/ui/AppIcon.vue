<script setup lang="ts">
/**
 * Lightweight linear SVG icons for desktop shell / chat chrome.
 * Prefer this over Chinese glyphs or emoji as nav/tool icons.
 */
withDefaults(
  defineProps<{
    name:
      | 'message'
      | 'contacts'
      | 'bell'
      | 'compass'
      | 'bot'
      | 'activity'
      | 'settings'
      | 'search'
      | 'plus'
      | 'more'
      | 'phone'
      | 'emoji'
      | 'paperclip'
      | 'image'
      | 'code'
      | 'folder'
      | 'send'
      | 'download'
      | 'copy'
      | 'close'
      | 'chevron-right'
      | 'chevron-down'
      | 'filter'
      | 'users'
      | 'user-plus'
      | 'heart'
      | 'minimize'
      | 'maximize'
      | 'restore'
      | 'menu'
      | 'zoom'
      | 'star'
      | 'check'
      | 'quote'
      | 'undo'
      | 'trash'
      | 'play'
      | 'pencil'
      | 'external-link'
      | 'logout'
      | 'info'
      | 'mute'
      | 'pin'
      | 'back'
      | 'camera'
      | 'plane'
      | 'coffee'
      | 'book'
    size?: number
  }>(),
  { size: 18 }
)
</script>

<template>
  <svg
    class="app-icon"
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    fill="none"
    aria-hidden="true"
  >
    <template v-if="name === 'message'">
      <path d="M4 6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v7A2.5 2.5 0 0 1 17.5 16H9l-4 3.5V6.5Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'contacts'">
      <circle cx="9" cy="8" r="3" stroke="currentColor" stroke-width="1.6" />
      <path d="M3.5 18c1.2-2.6 3.2-3.8 5.5-3.8S13.3 15.4 14.5 18" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
      <circle cx="17" cy="9" r="2.2" stroke="currentColor" stroke-width="1.5" />
      <path d="M16 14.2c1.8.2 3.2 1.2 4 2.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'bell'">
      <path d="M6 16V11a6 6 0 1 1 12 0v5l1.5 2H4.5L6 16Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
      <path d="M10 19a2 2 0 0 0 4 0" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'compass'">
      <circle cx="12" cy="12" r="8" stroke="currentColor" stroke-width="1.6" />
      <path d="m14.8 9.2-1.6 4.4-4.4 1.6 1.6-4.4 4.4-1.6Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'bot'">
      <rect x="5" y="8" width="14" height="11" rx="3" stroke="currentColor" stroke-width="1.6" />
      <path d="M12 4v4M9 13h.01M15 13h.01" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'activity'">
      <path d="M4 14h3l2-6 3 10 2-5h4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'settings'">
      <circle cx="12" cy="12" r="3" stroke="currentColor" stroke-width="1.6" />
      <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1A1.7 1.7 0 0 0 9 19.4a1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1A1.7 1.7 0 0 0 4.6 15a1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1A1.7 1.7 0 0 0 4.6 9a1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'search'">
      <circle cx="11" cy="11" r="6" stroke="currentColor" stroke-width="1.6" />
      <path d="m16 16 3.5 3.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'plus'">
      <path d="M12 5v14M5 12h14" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'more'">
      <circle cx="6" cy="12" r="1.4" fill="currentColor" />
      <circle cx="12" cy="12" r="1.4" fill="currentColor" />
      <circle cx="18" cy="12" r="1.4" fill="currentColor" />
    </template>
    <template v-else-if="name === 'phone'">
      <path d="M7.5 4.5h3L12 8l-2 1.5a11 11 0 0 0 4.5 4.5L16 12l3.5 1.5v3a2 2 0 0 1-2 2A14.5 14.5 0 0 1 5.5 6.5a2 2 0 0 1 2-2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'emoji'">
      <circle cx="12" cy="12" r="8" stroke="currentColor" stroke-width="1.6" />
      <path d="M9 10h.01M15 10h.01M9 14.5c1 .9 2 .9 3 .9s2 0 3-.9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'paperclip'">
      <path d="m15 7-6.5 6.5a2.5 2.5 0 0 0 3.5 3.5L18 11a4 4 0 0 0-5.7-5.7L6 11.7a5.5 5.5 0 0 0 7.8 7.8L19 14" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'image'">
      <rect x="4" y="5" width="16" height="14" rx="2" stroke="currentColor" stroke-width="1.6" />
      <circle cx="9" cy="10" r="1.5" stroke="currentColor" stroke-width="1.4" />
      <path d="m8 16 3-3 2 2 3-3 2 2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'code'">
      <path d="m8 8-4 4 4 4M16 8l4 4-4 4M13 6l-2 12" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'folder'">
      <path d="M3.5 8.5V7a2 2 0 0 1 2-2H9l2 2h7.5a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-6.5Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'send'">
      <path d="M4 11.5 19.5 4 12 20l-1.5-7L4 11.5Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'download'">
      <path d="M12 4v10M8 10l4 4 4-4M5 18h14" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'copy'">
      <rect x="8" y="8" width="11" height="11" rx="2" stroke="currentColor" stroke-width="1.6" />
      <path d="M6 15V6a2 2 0 0 1 2-2h9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'close'">
      <path d="m7 7 10 10M17 7 7 17" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'chevron-right'">
      <path d="m9 6 6 6-6 6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'chevron-down'">
      <path d="m6 9 6 6 6-6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'filter'">
      <path d="M4 6h16M7 12h10M10 18h4" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'users'">
      <circle cx="9" cy="9" r="3" stroke="currentColor" stroke-width="1.6" />
      <path d="M3.5 18c1-2.8 3-4.2 5.5-4.2S13.5 15.2 14.5 18" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
      <circle cx="17" cy="10" r="2.2" stroke="currentColor" stroke-width="1.5" />
      <path d="M16.2 14.5c1.7.3 3 1.3 3.8 2.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'user-plus'">
      <circle cx="10" cy="9" r="3" stroke="currentColor" stroke-width="1.6" />
      <path d="M4 18c1.1-2.8 3.1-4.2 6-4.2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
      <path d="M17 9v6M14 12h6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'heart'">
      <path d="M12 19s-6.5-4.2-8.2-7.2C2.4 9.6 3.2 6.8 5.8 6.1c1.7-.4 3.3.3 4.2 1.6.9-1.3 2.5-2 4.2-1.6 2.6.7 3.4 3.5 2 5.7C18.5 14.8 12 19 12 19Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'minimize'">
      <path d="M6 12h12" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'maximize'">
      <rect x="6" y="6" width="12" height="12" rx="1.5" stroke="currentColor" stroke-width="1.6" />
    </template>
    <template v-else-if="name === 'restore'">
      <rect x="8" y="8" width="10" height="10" rx="1.2" stroke="currentColor" stroke-width="1.5" />
      <path d="M6 14V6h8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'menu'">
      <path d="M5 7h14M5 12h14M5 17h14" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'zoom'">
      <circle cx="11" cy="11" r="6" stroke="currentColor" stroke-width="1.6" />
      <path d="m16 16 3.5 3.5M9 11h4M11 9v4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'star'">
      <path d="m12 4.5 2.1 4.3 4.7.7-3.4 3.3.8 4.7L12 15.8 7.8 17.5l.8-4.7-3.4-3.3 4.7-.7L12 4.5Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'check'">
      <rect x="5" y="5" width="14" height="14" rx="2" stroke="currentColor" stroke-width="1.6" />
      <path d="m8.5 12 2.2 2.2 4.8-4.8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'quote'">
      <path d="M8 17H5.5A2.5 2.5 0 0 1 3 14.5V13a4 4 0 0 1 4-4h1v8Zm11 0h-2.5A2.5 2.5 0 0 1 14 14.5V13a4 4 0 0 1 4-4h1v8Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'undo'">
      <path d="M9 8H5V4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
      <path d="M5 8a7 7 0 1 1-1.2 6.2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'trash'">
      <path d="M5 8h14M10 4h4M9 8v10a1 1 0 0 0 1 1h4a1 1 0 0 0 1-1V8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'play'">
      <path d="M8 6.5v11l10-5.5L8 6.5Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'pencil'">
      <path d="M14.5 4.5 19 9l-9.5 9.5H5v-4.5L14.5 4.5Z" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
      <path d="m12.5 6.5 4 4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'external-link'">
      <path d="M14 5h5v5M19 5l-8 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
      <path d="M11 5H7a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'logout'">
      <path d="M10 5H7a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h3" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
      <path d="M14 8l4 4-4 4M18 12H10" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'info'">
      <circle cx="12" cy="12" r="8" stroke="currentColor" stroke-width="1.6" />
      <path d="M12 11v5" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
      <circle cx="12" cy="8" r="1" fill="currentColor" />
    </template>
    <template v-else-if="name === 'mute'">
      <path d="M6 16V11a6 6 0 0 1 9.6-4.8M18 11v5l1.5 2h-11" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
      <path d="M10 19a2 2 0 0 0 4 0M5 5l14 14" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'pin'">
      <path d="M9 4h6l-1 5 3 3-4 1v6l-1 1-1-1v-6l-4-1 3-3L9 4Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'back'">
      <path d="M19 12H6M11 6l-6 6 6 6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'camera'">
      <path d="M4 8h3l1.5-2h7L17 8h3v10H4V8Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
      <circle cx="12" cy="13" r="3" stroke="currentColor" stroke-width="1.5" />
    </template>
    <template v-else-if="name === 'plane'">
      <path d="m4 13 16-7-4 14-4-5-5 2 1-4-4-0Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
    </template>
    <template v-else-if="name === 'coffee'">
      <path d="M5 9h11v6a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3V9Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
      <path d="M16 10h2a2 2 0 0 1 0 4h-2M7 5v2M11 5v2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    </template>
    <template v-else-if="name === 'book'">
      <path d="M5 5h5a3 3 0 0 1 2 1 3 3 0 0 1 2-1h5v12h-5a2 2 0 0 0-2 1 2 2 0 0 0-2-1H5V5Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
      <path d="M12 6v12" stroke="currentColor" stroke-width="1.5" />
    </template>
  </svg>
</template>

<style scoped>
.app-icon {
  display: block;
  flex-shrink: 0;
}
</style>
