import { describe, expect, it } from 'vitest'
import { createWebAdapter } from '../../src/platform/web'

describe('DesktopBridge browser fallback', () => {
  it('does not require window.devSphere', async () => {
    delete window.devSphere
    const web = createWebAdapter()
    const info = await web.getRuntimeInfo()
    expect(info.platform).toBe('web')
    const restored = await web.session.restore()
    expect(restored.status).toBe('anonymous')
  })
})
