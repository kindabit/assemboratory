/**
 * 全屏切换。
 *
 * 使用 Fullscreen API；不支持的浏览器（例如 iPhone 上的 Safari）无法由网页自行进入全屏，
 * `supported` 为 false，由调用方给出“添加到主屏幕”的指引。
 */

import { useCallback, useEffect, useMemo, useState } from 'react'

interface PrefixedDocument extends Document {
  webkitFullscreenEnabled?: boolean
  webkitFullscreenElement?: Element | null
  webkitExitFullscreen?: () => Promise<void> | void
}

interface PrefixedElement extends HTMLElement {
  webkitRequestFullscreen?: () => Promise<void> | void
}

function fullscreenElement(): Element | null {
  const doc = document as PrefixedDocument
  return doc.fullscreenElement ?? doc.webkitFullscreenElement ?? null
}

/** 已经以独立应用方式启动（主屏幕图标、已全屏）时不需要再提供全屏按钮。 */
export function isStandalone(): boolean {
  const standalone = (navigator as Navigator & { standalone?: boolean }).standalone
  if (standalone === true) {
    return true
  }
  if (typeof window.matchMedia !== 'function') {
    return false
  }
  return window.matchMedia('(display-mode: standalone)').matches || window.matchMedia('(display-mode: fullscreen)').matches
}

/** iOS（含 iPadOS 把 UA 伪装成 Macintosh 的情况）。 */
export function isIOS(): boolean {
  if (/iPad|iPhone|iPod/.test(navigator.userAgent)) {
    return true
  }
  return navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1
}

export function isFullscreenSupported(): boolean {
  const doc = document as PrefixedDocument
  return (doc.fullscreenEnabled === true || doc.webkitFullscreenEnabled === true) && !isStandalone()
}

export interface FullscreenController {
  supported: boolean
  active: boolean
  /** 用户取消或系统拒绝时静默保持原状。 */
  toggle(): void
}

export function useFullscreen(): FullscreenController {
  const supported = useMemo(() => isFullscreenSupported(), [])
  const [active, setActive] = useState(() => fullscreenElement() !== null)

  useEffect(() => {
    const sync = () => setActive(fullscreenElement() !== null)
    document.addEventListener('fullscreenchange', sync)
    document.addEventListener('webkitfullscreenchange', sync)
    return () => {
      document.removeEventListener('fullscreenchange', sync)
      document.removeEventListener('webkitfullscreenchange', sync)
    }
  }, [])

  const toggle = useCallback(() => {
    const doc = document as PrefixedDocument
    const root = document.documentElement as PrefixedElement
    const request =
      fullscreenElement() !== null
        ? (doc.exitFullscreen?.() ?? doc.webkitExitFullscreen?.())
        : (root.requestFullscreen?.({ navigationUI: 'hide' }) ?? root.webkitRequestFullscreen?.())
    void Promise.resolve(request).catch(() => {
      // 用户手势、系统策略都可能拒绝进入全屏；此时保持当前状态即可。
    })
  }, [])

  return { supported, active, toggle }
}
