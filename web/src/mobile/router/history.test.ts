import { afterEach, describe, expect, it, vi } from 'vitest'
import { waitFor } from '@testing-library/react'

import { deferred } from '@/test/fakes'

import { MobileHistory } from './history'

let history: MobileHistory | null = null

function createHistory(href = '/mobile'): MobileHistory {
  window.history.replaceState(null, '', href)
  history = new MobileHistory(window)
  return history
}

/** 模拟浏览器后退：地址已经变化，随后触发 popstate。 */
function popTo(href: string): void {
  window.history.pushState(null, '', href)
  window.dispatchEvent(new PopStateEvent('popstate'))
}

afterEach(() => {
  history?.dispose()
  history = null
})

describe('MobileHistory', () => {
  it('publishes a new snapshot after navigating', async () => {
    const instance = createHistory()
    const listener = vi.fn()
    instance.subscribe(listener)

    await expect(instance.navigate('/mobile/agents/a1?x=1')).resolves.toBe(true)

    expect(instance.getSnapshot()).toEqual({ pathname: '/mobile/agents/a1', search: '?x=1' })
    expect(window.location.pathname).toBe('/mobile/agents/a1')
    expect(listener).toHaveBeenCalledTimes(1)
  })

  it('treats navigating to the current location as a no-op', async () => {
    const instance = createHistory('/mobile/new')
    const listener = vi.fn()
    instance.subscribe(listener)

    await expect(instance.navigate('/mobile/new')).resolves.toBe(true)

    expect(listener).not.toHaveBeenCalled()
  })

  it('replaces the current entry without growing history', async () => {
    const instance = createHistory()

    await instance.navigate('/mobile/new', { replace: true })
    instance.back('/mobile')

    // 没有本次会话压入的记录：直接回到 fallback 并替换当前记录。
    await waitFor(() => expect(window.location.pathname).toBe('/mobile'))
    expect(instance.getSnapshot().pathname).toBe('/mobile')
  })

  it('goes back through the browser when the session pushed entries', async () => {
    const instance = createHistory()
    await instance.navigate('/mobile/new')

    instance.back('/mobile')

    await waitFor(() => expect(instance.getSnapshot().pathname).toBe('/mobile'))
    expect(window.location.pathname).toBe('/mobile')
  })

  it('blocks navigation when the guard refuses', async () => {
    const instance = createHistory()
    instance.setGuard(() => false)

    await expect(instance.navigate('/mobile/new')).resolves.toBe(false)

    expect(window.location.pathname).toBe('/mobile')
    expect(instance.getSnapshot().pathname).toBe('/mobile')
  })

  it('waits for an async guard and ignores other navigations meanwhile', async () => {
    const instance = createHistory()
    const gate = deferred<boolean>()
    instance.setGuard(() => gate.promise)

    const pending = instance.navigate('/mobile/new')
    await expect(instance.navigate('/mobile/agents/a1')).resolves.toBe(false)

    gate.resolve(true)
    await expect(pending).resolves.toBe(true)
    expect(instance.getSnapshot().pathname).toBe('/mobile/new')
  })

  it('keeps the page and restores the address when a back navigation is refused', async () => {
    const instance = createHistory()
    await instance.navigate('/mobile/agents/a1')
    instance.setGuard(() => false)

    popTo('/mobile')

    await waitFor(() => expect(window.location.pathname).toBe('/mobile/agents/a1'))
    expect(instance.getSnapshot().pathname).toBe('/mobile/agents/a1')
  })

  it('follows a back navigation the guard allows', async () => {
    const instance = createHistory()
    await instance.navigate('/mobile/agents/a1')

    popTo('/mobile')

    await waitFor(() => expect(instance.getSnapshot().pathname).toBe('/mobile'))
  })
})
