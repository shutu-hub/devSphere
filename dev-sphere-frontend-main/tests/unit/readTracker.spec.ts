import { describe, expect, it } from 'vitest'
import {
  computeLocalReadMark,
  shouldSuppressUnreadBadge
} from '../../src/features/im/readTracker'

describe('readTracker', () => {
  it('requires foreground + visible + room + viewport', () => {
    expect(
      computeLocalReadMark({
        roomId: 'r1',
        windowFocused: true,
        documentVisible: true,
        appForeground: true,
        visibleLocalKeys: ['m1']
      })?.serverConfirmed
    ).toBe(false)

    expect(
      computeLocalReadMark({
        roomId: 'r1',
        windowFocused: false,
        documentVisible: true,
        appForeground: true,
        visibleLocalKeys: ['m1']
      })
    ).toBeNull()
  })

  it('does not claim peer read receipts', () => {
    const mark = computeLocalReadMark({
      roomId: 'r1',
      windowFocused: true,
      documentVisible: true,
      appForeground: true,
      visibleLocalKeys: ['m1']
    })
    expect(mark?.serverConfirmed).toBe(false)
    expect(shouldSuppressUnreadBadge('r1', 'r1', mark)).toBe(true)
    expect(shouldSuppressUnreadBadge('r2', 'r1', mark)).toBe(false)
  })
})
