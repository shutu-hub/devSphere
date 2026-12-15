import { describe, expect, it } from 'vitest'
import { deserializeWindowBounds, serializeWindowBounds } from '../../shared/codec'

describe('window state serialization', () => {
  it('round-trips bounds', () => {
    const input = { x: 10.2, y: 20.8, width: 1440.4, height: 900.6, isMaximized: true }
    const serialized = serializeWindowBounds(input)
    expect(serialized).toEqual({
      x: 10,
      y: 21,
      width: 1440,
      height: 901,
      isMaximized: true
    })
    expect(deserializeWindowBounds(serialized)).toEqual(serialized)
  })

  it('rejects invalid payloads', () => {
    expect(deserializeWindowBounds(null)).toBeNull()
    expect(deserializeWindowBounds({ x: 'a' })).toBeNull()
  })
})
