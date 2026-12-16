import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from 'react'

const POSITION_EPSILON = 1

export interface UseStickyScrollOptions {
  /** 是否锁定在底部并持续跟随最新内容。 */
  locked: boolean
  /** 用户滚动导致锁定状态变化时调用。 */
  onLockedChange(locked: boolean): void
  /** 判定“已经滚动到底部”的像素阈值。 */
  threshold?: number
}

export interface StickyScrollController {
  viewportRef: RefObject<HTMLDivElement | null>
  onScroll(): void
  scrollToBottom(): void
}

function maxScrollTop(node: HTMLElement): number {
  return Math.max(0, node.scrollHeight - node.clientHeight)
}

function isNearBottom(node: HTMLElement, threshold: number): boolean {
  return maxScrollTop(node) - node.scrollTop <= threshold
}

/**
 * 聊天消息区的贴底跟随。
 *
 * 滚动事件是异步派发的：代码写入 `scrollTop` 后、事件到达前，内容可能
 * 已经增长了很多。因此锁定状态下不能再用“当前距底部是否小于阈值”判断
 * 事件来源，而是记录最近一次程序化滚动的位置，只有滚动位置明显小于它
 * （用户向上滚动）时才解除锁定。内容或视口尺寸变化也由 ResizeObserver
 * 兜底，避免 Markdown/图片异步撑高后停在半截。
 */
export function useStickyScroll({ locked, onLockedChange, threshold = 48 }: UseStickyScrollOptions): StickyScrollController {
  const viewportRef = useRef<HTMLDivElement>(null)
  const programmaticTopRef = useRef(0)

  const scrollToBottom = useCallback(() => {
    const node = viewportRef.current
    if (!node) return
    node.scrollTop = maxScrollTop(node)
    programmaticTopRef.current = node.scrollTop
  }, [])

  // 每次渲染后都检查一次，确保消息、流式输出或加载状态变化后仍贴在底部。
  useLayoutEffect(() => {
    if (locked) scrollToBottom()
  })

  useEffect(() => {
    const node = viewportRef.current
    if (!locked || !node || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(() => {
      scrollToBottom()
    })
    observer.observe(node)
    if (node.firstElementChild instanceof Element) {
      observer.observe(node.firstElementChild)
    }
    return () => observer.disconnect()
  }, [locked, scrollToBottom])

  const onScroll = useCallback(() => {
    const node = viewportRef.current
    if (!node) return
    const top = node.scrollTop
    if (locked) {
      if (top >= programmaticTopRef.current - POSITION_EPSILON) {
        programmaticTopRef.current = Math.max(programmaticTopRef.current, top)
        return
      }
      // 内容或视口收缩时浏览器会把 scrollTop 夹到新的底部，这不是用户上翻。
      if (maxScrollTop(node) - top <= POSITION_EPSILON) {
        programmaticTopRef.current = top
        return
      }
      onLockedChange(false)
      return
    }
    if (isNearBottom(node, threshold)) {
      onLockedChange(true)
    }
  }, [locked, onLockedChange, threshold])

  return { viewportRef, onScroll, scrollToBottom }
}
