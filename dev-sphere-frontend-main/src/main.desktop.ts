import { bootstrapDesktopApp } from './app/bootstrap'
import './styles/desktop.css'

bootstrapDesktopApp('#app').catch((error: unknown) => {
  const message = error instanceof Error ? error.message : String(error)
  const root = document.querySelector('#app')
  if (root) {
    root.textContent = `Desktop bootstrap failed: ${message}`
  }
  console.error('[desktop] bootstrap failed', error)
})
