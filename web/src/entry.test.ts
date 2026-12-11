import { describe, expect, it, vi } from 'vitest'

import indexHtml from '../index.html?raw'

import { DESKTOP_BASE, isDesktopPath, isMobilePath, MOBILE_BASE } from './entry'

/** `index.html` 里没有属性的内联脚本；应用入口是带 `type="module"` 的另一个标签。 */
function rootRedirectScript(): string {
  const scripts = [...indexHtml.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((match) => match[1] ?? '')
  const script = scripts.find((code) => code.includes('location.replace'))
  if (script === undefined) {
    throw new Error('index.html 缺少根路径跳转脚本')
  }
  return script
}

interface RedirectOptions {
  pathname?: string
  search?: string
  hash?: string
  /** 主指针是否为手指。 */
  coarse?: boolean
  screen?: { width: number; height: number }
  /** 浏览器是否提供 `matchMedia`。 */
  matchMedia?: boolean
}

/** 在给定的环境里执行 `index.html` 的根路径跳转脚本，返回 `location.replace` 的调用。 */
function runRootRedirect(options: RedirectOptions = {}) {
  const replace = vi.fn()
  const location = { pathname: options.pathname ?? '/', search: options.search ?? '', hash: options.hash ?? '', replace }
  const screen = options.screen ?? { width: 1440, height: 900 }
  const matchMedia = options.matchMedia === false ? undefined : (query: string) => ({ matches: options.coarse === true && query === '(pointer: coarse)' })
  new Function('location', 'matchMedia', 'screen', rootRedirectScript())(location, matchMedia, screen)
  return replace
}

describe('地址前缀', () => {
  it('accepts each base path and everything below it', () => {
    expect(isMobilePath(MOBILE_BASE)).toBe(true)
    expect(isMobilePath(`${MOBILE_BASE}/agents/a1`)).toBe(true)
    expect(isDesktopPath(DESKTOP_BASE)).toBe(true)
    expect(isDesktopPath(`${DESKTOP_BASE}/anything`)).toBe(true)
  })

  it('rejects the other side, the root and look-alikes', () => {
    expect(isMobilePath(DESKTOP_BASE)).toBe(false)
    expect(isDesktopPath(MOBILE_BASE)).toBe(false)
    expect(isMobilePath('/')).toBe(false)
    expect(isDesktopPath('/')).toBe(false)
    expect(isMobilePath('/mobile-data')).toBe(false)
    expect(isDesktopPath('/desktops')).toBe(false)
  })
})

describe('根路径跳转脚本', () => {
  it('sends phones to the mobile entry and keeps the query string and hash', () => {
    const replace = runRootRedirect({ coarse: true, screen: { width: 390, height: 844 }, search: '?a=1', hash: '#x' })
    expect(replace).toHaveBeenCalledExactlyOnceWith(`${MOBILE_BASE}?a=1#x`)
  })

  it('sends mouse-driven windows to the desktop entry', () => {
    expect(runRootRedirect()).toHaveBeenCalledExactlyOnceWith(DESKTOP_BASE)
  })

  it('treats tablets as desktop', () => {
    const replace = runRootRedirect({ coarse: true, screen: { width: 820, height: 1180 } })
    expect(replace).toHaveBeenCalledExactlyOnceWith(DESKTOP_BASE)
  })

  it('falls back to desktop when the device cannot be judged', () => {
    expect(runRootRedirect({ coarse: true, screen: { width: 0, height: 0 } })).toHaveBeenCalledExactlyOnceWith(DESKTOP_BASE)
    expect(runRootRedirect({ coarse: true, matchMedia: false })).toHaveBeenCalledExactlyOnceWith(DESKTOP_BASE)
  })

  it('also redirects the index document', () => {
    expect(runRootRedirect({ pathname: '/index.html' })).toHaveBeenCalledExactlyOnceWith(DESKTOP_BASE)
  })

  it('leaves every other address alone', () => {
    for (const pathname of [MOBILE_BASE, `${MOBILE_BASE}/agents/a1`, DESKTOP_BASE, '/unknown']) {
      expect(runRootRedirect({ pathname })).not.toHaveBeenCalled()
    }
  })
})
