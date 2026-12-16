import { act, fireEvent, renderHook } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { useStickyScroll, type UseStickyScrollOptions } from './useStickyScroll'

function renderSticky(initial: Omit<UseStickyScrollOptions, 'onLockedChange'> & { onLockedChange?: (locked: boolean) => void }) {
  const onLockedChange = initial.onLockedChange ?? vi.fn()
  let content = 0
  const view = renderHook(
    ({ locked, threshold }: { locked: boolean; threshold: number | undefined }) => {
      const controller = useStickyScroll({ locked, onLockedChange, threshold })
      return { ...controller, content }
    },
    {
      initialProps: { locked: initial.locked, threshold: initial.threshold },
    },
  )

  // 让 hook 的 ref 指向一个可控尺寸的滚动容器，并接入最新的 onScroll。
  const node = document.createElement('div')
  let scrollHeight = 0
  let clientHeight = 0
  Object.defineProperty(node, 'scrollHeight', { configurable: true, get: () => scrollHeight })
  Object.defineProperty(node, 'clientHeight', { configurable: true, get: () => clientHeight })
  node.addEventListener('scroll', () => view.result.current.onScroll())
  view.result.current.viewportRef.current = node

  function setGeometry(nextScrollHeight: number, nextClientHeight: number) {
    scrollHeight = nextScrollHeight
    clientHeight = nextClientHeight
  }

  function rerenderContent(locked: boolean) {
    content += 1
    view.rerender({ locked, threshold: initial.threshold })
  }

  return { view, node, onLockedChange, setGeometry, rerenderContent }
}

describe('useStickyScroll', () => {
  it('锁定状态下在内容增长后保持贴底', () => {
    const value = renderSticky({ locked: true })
    value.setGeometry(1000, 400)
    act(() => value.rerenderContent(true))
    expect(value.node.scrollTop).toBe(600)

    value.setGeometry(2000, 400)
    act(() => value.rerenderContent(true))
    expect(value.node.scrollTop).toBe(1600)
  })

  it('快速输出时异步派发的程序化滚动事件不会解除锁定', () => {
    const value = renderSticky({ locked: true })
    value.setGeometry(1000, 400)
    act(() => value.rerenderContent(true))
    expect(value.node.scrollTop).toBe(600)

    // 内容在一帧内暴涨超过阈值，此时才收到上一条程序化滚动的 scroll 事件。
    value.setGeometry(3000, 400)
    fireEvent.scroll(value.node)
    expect(value.onLockedChange).not.toHaveBeenCalled()

    act(() => value.rerenderContent(true))
    expect(value.node.scrollTop).toBe(2600)
    fireEvent.scroll(value.node)
    expect(value.onLockedChange).not.toHaveBeenCalled()
  })

  it('用户向上滚动时解除锁定，解锁后内容增长不再强制滚动', () => {
    const value = renderSticky({ locked: true })
    value.setGeometry(1000, 400)
    act(() => value.rerenderContent(true))

    value.node.scrollTop = 200
    fireEvent.scroll(value.node)
    expect(value.onLockedChange).toHaveBeenCalledWith(false)

    act(() => value.view.rerender({ locked: false, threshold: undefined }))
    value.setGeometry(2000, 400)
    act(() => value.rerenderContent(false))
    expect(value.node.scrollTop).toBe(200)
  })

  it('解锁后再次滚动到底部会重新锁定', () => {
    const value = renderSticky({ locked: false })
    value.setGeometry(2000, 400)
    value.node.scrollTop = 100
    act(() => value.rerenderContent(false))
    expect(value.onLockedChange).not.toHaveBeenCalled()

    value.node.scrollTop = 1500
    fireEvent.scroll(value.node)
    expect(value.onLockedChange).not.toHaveBeenCalled()

    value.node.scrollTop = 1560
    fireEvent.scroll(value.node)
    expect(value.onLockedChange).toHaveBeenCalledWith(true)
  })

  it('视口变大把 scrollTop 夹到底部时仍保持锁定', () => {
    const value = renderSticky({ locked: true })
    value.setGeometry(1000, 400)
    act(() => value.rerenderContent(true))
    expect(value.node.scrollTop).toBe(600)

    value.setGeometry(1000, 600)
    value.node.scrollTop = 400
    fireEvent.scroll(value.node)
    expect(value.onLockedChange).not.toHaveBeenCalled()
  })

  it('scrollToBottom 直接滚到底部', () => {
    const value = renderSticky({ locked: false })
    value.setGeometry(1200, 400)
    act(() => value.view.result.current.scrollToBottom())
    expect(value.node.scrollTop).toBe(800)
  })
})
