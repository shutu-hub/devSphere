import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import SchedulingPanel from '../../src/components/agent/SchedulingPanel.vue'
import { FIXTURE_ACTIVITIES } from '../../src/features/activity/fixtureData'

describe('SchedulingPanel', () => {
  it('selects candidate by click and keyboard without merging busy and join', async () => {
    const activity = structuredClone(FIXTURE_ACTIVITIES['act-weekend-ai'])
    const wrapper = mount(SchedulingPanel, {
      props: {
        activity,
        status: 'ready',
        label: '演示数据'
      }
    })
    expect(wrapper.text()).toContain('忙闲：可用')
    expect(wrapper.text()).toContain('参加：待确认')
    expect(wrapper.get('[data-testid="availability-summary"]').text()).toMatch(/忙闲结果/)

    await wrapper.get('[data-testid="candidate-cand-sat-15"]').trigger('click')
    expect(wrapper.emitted('select')?.[0]).toEqual(['cand-sat-15'])

    await wrapper.get('[data-testid="candidate-cand-sat-20"]').trigger('keydown', { key: 'Enter' })
    expect(wrapper.emitted('select')?.[1]).toEqual(['cand-sat-20'])
  })

  it('preview button stays disabled without selection', () => {
    const activity = structuredClone(FIXTURE_ACTIVITIES['act-weekend-ai'])
    activity.selectedCandidateId = null
    const wrapper = mount(SchedulingPanel, {
      props: { activity, status: 'ready' }
    })
    expect(wrapper.get('[data-testid="open-invite-preview"]').attributes('disabled')).toBeDefined()
  })

  it('shows empty candidate state', () => {
    const activity = structuredClone(FIXTURE_ACTIVITIES['act-empty-candidates'])
    const wrapper = mount(SchedulingPanel, {
      props: { activity, status: 'ready' }
    })
    expect(wrapper.text()).toContain('暂无候选时间')
  })
})
