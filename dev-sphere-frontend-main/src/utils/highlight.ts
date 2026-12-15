import hljs from 'highlight.js/lib/core'
import bash from 'highlight.js/lib/languages/bash'
import go from 'highlight.js/lib/languages/go'
import java from 'highlight.js/lib/languages/java'
import javascript from 'highlight.js/lib/languages/javascript'
import json from 'highlight.js/lib/languages/json'
import python from 'highlight.js/lib/languages/python'
import sql from 'highlight.js/lib/languages/sql'
import typescript from 'highlight.js/lib/languages/typescript'
import xml from 'highlight.js/lib/languages/xml'

hljs.registerLanguage('javascript', javascript)
hljs.registerLanguage('typescript', typescript)
hljs.registerLanguage('python', python)
hljs.registerLanguage('java', java)
hljs.registerLanguage('go', go)
hljs.registerLanguage('sql', sql)
hljs.registerLanguage('json', json)
hljs.registerLanguage('bash', bash)
hljs.registerLanguage('xml', xml)
hljs.registerAliases(['js', 'jsx'], { languageName: 'javascript' })
hljs.registerAliases(['ts', 'tsx'], { languageName: 'typescript' })
hljs.registerAliases(['py'], { languageName: 'python' })
hljs.registerAliases(['sh', 'shell', 'zsh'], { languageName: 'bash' })
hljs.registerAliases(['html', 'svg'], { languageName: 'xml' })

const ALIASES: Record<string, string> = {
  ts: 'typescript',
  tsx: 'typescript',
  js: 'javascript',
  jsx: 'javascript',
  py: 'python',
  sh: 'bash',
  shell: 'bash',
  zsh: 'bash',
  html: 'xml',
  svg: 'xml',
  text: 'plaintext',
  plaintext: 'plaintext'
}

const cache = new Map<string, string>()
const CACHE_LIMIT = 40

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

/** Syntax-highlight code; output is safe for v-html (hljs escapes input). */
export function highlightCode(code: string, language?: string): string {
  const raw = (language ?? 'text').trim().toLowerCase()
  const normalized = ALIASES[raw] ?? raw
  if (normalized === 'plaintext') return escapeHtml(code)

  const key = `${normalized}:${code}`
  const cached = cache.get(key)
  if (cached != null) return cached

  let html: string
  try {
    html = hljs.highlight(code, {
      language: hljs.getLanguage(normalized) ? normalized : 'plaintext',
      ignoreIllegals: true
    }).value
  } catch {
    html = escapeHtml(code)
  }

  if (cache.size >= CACHE_LIMIT) {
    const first = cache.keys().next().value
    if (first) cache.delete(first)
  }
  cache.set(key, html)
  return html
}

export function normalizeCodeLanguage(language?: string): string {
  const raw = (language ?? 'text').trim().toLowerCase()
  return ALIASES[raw] ?? (raw || 'text')
}
