import { afterEach, describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import CodeMessage from '../../src/components/chat/CodeMessage.vue'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'

afterEach(() => {
  resetPlatformForTests()
})

describe('CodeMessage', () => {
  it('highlights code and hides demo copy outside fixture', () => {
    const wrapper = mount(CodeMessage, {
      props: { code: 'const answer: number = 42', language: 'typescript' }
    })
    expect(wrapper.find('.hljs-keyword').exists()).toBe(true)
    expect(wrapper.text()).not.toContain('优化建议')
    expect(wrapper.find('button[disabled]').exists()).toBe(false)
  })

  it('shows fixture demo copy only in fixture mode', () => {
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    const wrapper = mount(CodeMessage, {
      props: { code: 'const a = 1', language: 'typescript' }
    })
    expect(wrapper.text()).toContain('1 条优化建议')
    expect(wrapper.find('button[disabled]').exists()).toBe(true)
  })
})
