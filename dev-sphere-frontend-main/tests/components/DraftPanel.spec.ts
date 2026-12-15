import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import DraftPanel from '../../src/components/agent/DraftPanel.vue'
import { FIXTURE_DRAFTS } from '../../src/features/agent/fixtureData'

describe('DraftPanel', () => {
  it('emits patch and save separately from create activity', async () => {
    const draft = structuredClone(FIXTURE_DRAFTS[0])
    const wrapper = mount(DraftPanel, {
      props: {
        draft,
        createStatus: 'idle'
      }
    })
    await wrapper.get('[data-testid="draft-title"]').setValue('新标题')
    expect(wrapper.emitted('patch')?.[0]?.[0]).toMatchObject({ title: '新标题' })

    await wrapper.get('[data-testid="draft-save"]').trigger('click')
    expect(wrapper.emitted('save')).toBeTruthy()

    await wrapper.get('[data-testid="draft-create-activity"]').trigger('click')
    expect(wrapper.emitted('createActivity')).toBeTruthy()
  })

  it('requires confirm before restore', async () => {
    const draft = structuredClone(FIXTURE_DRAFTS[0])
    const wrapper = mount(DraftPanel, { props: { draft } })
    await wrapper.get('.versions button').trigger('click')
    expect(wrapper.emitted('restore')).toBeFalsy()
    await wrapper.get('[data-testid="confirm-restore"]').trigger('click')
    expect(wrapper.emitted('restore')?.[0]).toEqual(['ver-1', true])
  })

  it('disables create when reason provided', () => {
    const draft = structuredClone(FIXTURE_DRAFTS[0])
    const wrapper = mount(DraftPanel, {
      props: {
        draft,
        createDisabledReason: '创建共享活动服务尚未接入'
      }
    })
    expect(wrapper.get('[data-testid="draft-create-activity"]').attributes('disabled')).toBeDefined()
  })
})
