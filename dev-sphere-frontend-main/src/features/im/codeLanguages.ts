export interface CodeLanguageOption {
  id: string
  label: string
}

export const CODE_LANGUAGES: CodeLanguageOption[] = [
  { id: 'typescript', label: 'TypeScript' },
  { id: 'javascript', label: 'JavaScript' },
  { id: 'python', label: 'Python' },
  { id: 'java', label: 'Java' },
  { id: 'go', label: 'Go' },
  { id: 'sql', label: 'SQL' },
  { id: 'json', label: 'JSON' },
  { id: 'bash', label: 'Bash' },
  { id: 'xml', label: 'HTML/XML' },
  { id: 'text', label: '纯文本' }
]
