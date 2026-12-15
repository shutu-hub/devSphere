import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import PeopleStarMap from '../../src/components/social/PeopleStarMap.vue'
import { FIXTURE_DISCOVERY_PEOPLE } from '../../tests/fixtures/social-data'

const people = FIXTURE_DISCOVERY_PEOPLE

describe('PeopleStarMap', () => {
  it('uses stable userId keys and selects from mouse and keyboard', async () => {
    const wrapper = mount(PeopleStarMap, {
      props: { people, selectedUserId: '10002', mode: 'map' }
    })
    const nodes = wrapper.findAll('circle.node')
    expect(nodes.length).toBe(people.length)
    await nodes[2].trigger('click')
    expect(wrapper.emitted('select')?.[0]).toEqual([people[2].userId])

    await wrapper.find('.canvas').trigger('keydown', { key: 'ArrowRight' })
    expect(wrapper.emitted('select')?.length).toBeGreaterThan(1)
  })

  it('offers a list alternative with accessible names', async () => {
    const wrapper = mount(PeopleStarMap, {
      props: { people, selectedUserId: '10002', mode: 'list' }
    })
    expect(wrapper.get('ul[aria-label="人物列表"]').exists()).toBe(true)
    await wrapper.get('ul button').trigger('click')
    expect(wrapper.emitted('select')?.[0]?.[0]).toBeTruthy()
  })

  it('zooms and resets without changing node coordinates', async () => {
    const wrapper = mount(PeopleStarMap, {
      props: { people, selectedUserId: '10002', mode: 'map' }
    })
    const before = wrapper.get('circle.node').attributes('cx')
    await wrapper.get('button[aria-label="放大"]').trigger('click')
    await wrapper.get('button[aria-label="重置缩放"]').trigger('click')
    expect(wrapper.get('circle.node').attributes('cx')).toBe(before)
  })

  it('renders empty others list without throwing', () => {
    const wrapper = mount(PeopleStarMap, {
      props: {
        people: people.filter((p) => p.node.isSelf),
        selectedUserId: '10001',
        mode: 'list'
      }
    })
    expect(wrapper.findAll('li').length).toBe(0)
  })
})
