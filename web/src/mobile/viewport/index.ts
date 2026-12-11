/**
 * 视口相关能力的公开入口。
 */

import { useEffect, useSyncExternalStore } from 'react'

import { viewport } from './viewport'

export { KEYBOARD_THRESHOLD, readViewportMetrics, ViewportStore } from './viewport'
export type { ViewportMetrics, ViewportSnapshot, ViewportTarget } from './viewport'

/** 挂载期间跟踪可见视口；输入法弹出或收起时同步 CSS 变量。 */
export function useViewportTracking(): void {
  useEffect(() => viewport.start(), [])
}

/** 输入法当前是否弹出。 */
export function useKeyboardOpen(): boolean {
  return useSyncExternalStore(viewport.subscribe, viewport.getSnapshot, viewport.getSnapshot).keyboardOpen
}

/** 会唤起输入法的可编辑元素。 */
const EDITABLE_SELECTOR = 'input:not([type]), input[type="text"], input[type="number"], input[type="password"], input[type="search"], input[type="email"], input[type="url"], input[type="tel"], textarea, [contenteditable="true"], .cm-content'

/**
 * 可见视口变化时，把当前聚焦的输入框重新滚到可见区域内。
 *
 * 输入法弹出后页面收缩，浏览器自带的“滚动到可见”各平台并不一致，可能把输入框留在
 * 底部操作栏后面。这里在布局更新后的下一帧再滚一次，保证输入框不被遮住。
 */
export function useRevealFocusedInput(): void {
  useEffect(() => {
    const reveal = () => {
      const active = document.activeElement
      if (!(active instanceof HTMLElement) || !active.matches(EDITABLE_SELECTOR) || typeof active.scrollIntoView !== 'function') {
        return
      }
      requestAnimationFrame(() => active.scrollIntoView({ block: 'nearest', inline: 'nearest' }))
    }
    const visualViewport = window.visualViewport
    visualViewport?.addEventListener('resize', reveal)
    return () => visualViewport?.removeEventListener('resize', reveal)
  }, [])
}
