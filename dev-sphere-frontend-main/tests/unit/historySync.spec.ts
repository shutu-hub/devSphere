import { describe, expect, it } from 'vitest'
import {
  beginHistoryRequest,
  completeHistoryRequest,
  createHistoryPageState,
  failHistoryRequest,
  mergeConversationSnapshot
} from '../../src/features/im/sync'

describe('historySync', () => {
  it('keeps hasMore true on failure', () => {
    let page = createHistoryPageState()
    const started = beginHistoryRequest(page, null)
    expect(started).not.toBeNull()
    page = started!
    page = failHistoryRequest(page, page.requestToken, {
      code: 'history_failed',
      message: 'network',
      retryable: true
    })
    expect(page.hasMore).toBe(true)
    expect(page.loading).toBe(false)
  })

  it('ignores stale request tokens', () => {
    let page = createHistoryPageState()
    const started = beginHistoryRequest(page, null)!
    page = completeHistoryRequest(started, started.requestToken + 1, 'c2', false)
    expect(page.loading).toBe(true)
  })

  it('blocks concurrent history requests', () => {
    const page = beginHistoryRequest(createHistoryPageState(), null)!
    expect(beginHistoryRequest(page, null)).toBeNull()
  })

  it('merges conversation snapshots without inventing rooms from history', () => {
    const merged = mergeConversationSnapshot(
      [
        {
          id: '1',
          type: 1,
          name: 'A',
          avatar: '',
          lastContent: 'old',
          activeTime: 1,
          unreadNum: 2,
          draft: 'draft'
        }
      ],
      [
        {
          id: '1',
          type: 1,
          name: 'A',
          avatar: '',
          lastContent: 'new',
          activeTime: 2,
          unreadNum: 0
        }
      ]
    )
    expect(merged[0]?.draft).toBe('draft')
    expect(merged[0]?.unreadNum).toBe(0)
    expect(merged[0]?.lastContent).toBe('new')
  })
})
