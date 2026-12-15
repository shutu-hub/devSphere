import { describe, expect, it } from 'vitest'
import { ref } from 'vue'
import { useComposer } from '../../src/features/im/useComposer'

describe('MessageComposer / useComposer', () => {
  it('does not send while IME composing', async () => {
    let sent = 0
    const sendKey = ref<'enter' | 'ctrlEnter'>('enter')
    const composer = useComposer({
      sendKey,
      onSend: async () => {
        sent += 1
        return true
      }
    })
    composer.text.value = '你好'
    composer.setComposing(true)
    const event = new KeyboardEvent('keydown', { key: 'Enter' })
    Object.defineProperty(event, 'isComposing', { value: true })
    composer.handleKeydown(event)
    expect(sent).toBe(0)

    composer.setComposing(false)
    composer.handleKeydown(new KeyboardEvent('keydown', { key: 'Enter' }))
    expect(sent).toBe(1)
  })

  it('supports ctrlEnter send mode', async () => {
    let sent = 0
    const sendKey = ref<'enter' | 'ctrlEnter'>('ctrlEnter')
    const composer = useComposer({
      sendKey,
      onSend: async () => {
        sent += 1
        return true
      }
    })
    composer.text.value = 'line'
    composer.handleKeydown(new KeyboardEvent('keydown', { key: 'Enter' }))
    expect(sent).toBe(0)
    composer.handleKeydown(
      new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true })
    )
    expect(sent).toBe(1)
  })
})
