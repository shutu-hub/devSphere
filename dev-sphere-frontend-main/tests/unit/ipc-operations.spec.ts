import { describe, expect, it } from 'vitest'
import { isApiOperation, unsupportedOperationError } from '../../shared/operations'

describe('IPC operation validation', () => {
  it('accepts known reserved operations only', () => {
    expect(isApiOperation('rooms.list')).toBe(true)
    expect(isApiOperation('not.real')).toBe(false)
    expect(isApiOperation(null)).toBe(false)
  })

  it('builds unsupported errors with operation metadata', () => {
    expect(unsupportedOperationError('rooms.list')).toMatchObject({
      code: 'unsupported',
      operation: 'rooms.list'
    })
  })
})

