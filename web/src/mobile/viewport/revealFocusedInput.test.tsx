import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'

import { useRevealFocusedInput } from './index'

function Harness() {
  useRevealFocusedInput()
  return (
    <div>
      <input aria-label="名称" />
      <input type="checkbox" aria-label="自动批准" />
      <button type="button">按钮</button>
    </div>
  )
}

function fakeVisualViewport() {
  const listeners = new Set<() => void>()
  const viewport = {
    addEventListener: (_type: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_type: string, listener: () => void) => listeners.delete(listener),
  }
  return {
    viewport,
    resize: () => {
      for (const listener of [...listeners]) {
        listener()
      }
    },
    get listenerCount() {
      return listeners.size
    },
  }
}

/** 等待 hook 里的 `requestAnimationFrame` 回调执行。 */
async function nextFrame(): Promise<void> {
  await new Promise((resolve) => requestAnimationFrame(() => resolve(null)))
}

describe('useRevealFocusedInput', () => {
  it('scrolls the focused text input into view when the visible viewport changes', async () => {
    const { viewport, resize } = fakeVisualViewport()
    vi.stubGlobal('visualViewport', viewport)
    const { unmount } = render(<Harness />)
    const input = screen.getByLabelText('名称')
    const scrollIntoView = vi.fn()
    input.scrollIntoView = scrollIntoView
    input.focus()

    resize()
    await nextFrame()

    expect(scrollIntoView).toHaveBeenCalledWith({ block: 'nearest', inline: 'nearest' })
    unmount()
    vi.unstubAllGlobals()
  })

  it('ignores checkboxes, buttons and unfocused inputs', async () => {
    const { viewport, resize } = fakeVisualViewport()
    vi.stubGlobal('visualViewport', viewport)
    render(<Harness />)

    const checkbox = screen.getByLabelText('自动批准')
    const checkboxScroll = vi.fn()
    checkbox.scrollIntoView = checkboxScroll
    checkbox.focus()
    resize()
    await nextFrame()
    expect(checkboxScroll).not.toHaveBeenCalled()

    const button = screen.getByRole('button', { name: '按钮' })
    const buttonScroll = vi.fn()
    button.scrollIntoView = buttonScroll
    fireEvent.click(button)
    resize()
    await nextFrame()
    expect(buttonScroll).not.toHaveBeenCalled()

    vi.unstubAllGlobals()
  })

  it('stops listening after unmount', () => {
    const fake = fakeVisualViewport()
    vi.stubGlobal('visualViewport', fake.viewport)
    const { unmount } = render(<Harness />)
    expect(fake.listenerCount).toBe(1)
    unmount()
    expect(fake.listenerCount).toBe(0)
    vi.unstubAllGlobals()
  })
})
