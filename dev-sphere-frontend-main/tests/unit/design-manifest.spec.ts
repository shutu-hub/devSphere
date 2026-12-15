import { existsSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { DESIGN_REFERENCES, DESIGN_SHOWCASE_PAGE } from '../../src/assets/design-manifest'

const repoRoot = resolve(__dirname, '../../..')

describe('design-manifest', () => {
  it('marks all references as reference-only with 4k dimensions', () => {
    expect(DESIGN_REFERENCES).toHaveLength(10)
    for (const item of DESIGN_REFERENCES) {
      expect(item.usage).toBe('reference-only')
      expect(item.width).toBe(3840)
      expect(item.height).toBe(2160)
    }
  })

  it('points to existing showcase assets in the repository', () => {
    expect(existsSync(resolve(repoRoot, DESIGN_SHOWCASE_PAGE))).toBe(true)
    for (const item of DESIGN_REFERENCES) {
      expect(existsSync(resolve(repoRoot, item.imagePath))).toBe(true)
    }
  })
})
