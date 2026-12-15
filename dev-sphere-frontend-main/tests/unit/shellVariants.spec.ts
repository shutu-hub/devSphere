import { describe, expect, it } from 'vitest'
import { getShellConfig, SHELL_VARIANT_CONFIG } from '../../src/shell/variants'
import type { ShellVariant } from '../../shared/contracts'

describe('shell variants', () => {
  it('uses the same compact icon rail on every main page variant', () => {
    const variants = Object.keys(SHELL_VARIANT_CONFIG) as ShellVariant[]
    for (const variant of variants) {
      const config = getShellConfig(variant)
      expect(config.navMode).toBe('icons')
      expect(config.navWidth).toBe(88)
      expect(config.agentLabel).toBe('我的 Agent')
    }
  })
})
