<script setup lang="ts">
import { computed } from 'vue'

const props = defineProps<{ text: string }>()

type Token = { type: 'text' | 'code'; value: string }

/** Safe backtick tokenizer: no Markdown, no v-html, unmatched ticks stay text. */
const tokens = computed<Token[]>(() => {
  const source = props.text ?? ''
  if (!source) return []
  const out: Token[] = []
  const re = /`([^`\n]+)`/g
  let last = 0
  let match: RegExpExecArray | null
  while ((match = re.exec(source)) !== null) {
    if (match.index > last) out.push({ type: 'text', value: source.slice(last, match.index) })
    out.push({ type: 'code', value: match[1] ?? '' })
    last = match.index + match[0].length
  }
  if (last < source.length) out.push({ type: 'text', value: source.slice(last) })
  return out
})
</script>

<template>
  <span class="inline-code-text">
    <template v-for="(token, index) in tokens" :key="index">
      <code v-if="token.type === 'code'" class="inline-code">{{ token.value }}</code>
      <span v-else>{{ token.value }}</span>
    </template>
  </span>
</template>

<style scoped>
.inline-code-text {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  word-break: break-word;
}

.inline-code {
  padding: 1px 5px;
  border-radius: 4px;
  background: rgb(31 35 41 / 7%);
  font-family: 'Cascadia Mono', Consolas, 'Courier New', monospace;
  font-size: 0.92em;
  color: #344054;
}
</style>
