import { describe, expect, it, vi } from 'vitest'

import { KEYBOARD_THRESHOLD, readViewportMetrics, VIEWPORT_HEIGHT_VARIABLE, VIEWPORT_TOP_VARIABLE, ViewportStore, type ViewportTarget } from './viewport'

class FakeVisualViewport {
  height: number
  offsetTop: number
  private readonly listeners = new Map<string, Set<() => void>>()

  constructor(height: number, offsetTop = 0) {
    this.height = height
    this.offsetTop = offsetTop
  }

  addEventListener(type: string, listener: () => void): void {
    const set = this.listeners.get(type) ?? new Set()
    set.add(listener)
    this.listeners.set(type, set)
  }

  removeEventListener(type: string, listener: () => void): void {
    this.listeners.get(type)?.delete(listener)
  }

  emit(type: 'resize' | 'scroll'): void {
    for (const listener of [...(this.listeners.get(type) ?? [])]) {
      listener()
    }
  }

  listenerCount(): number {
    let total = 0
    for (const set of this.listeners.values()) {
      total += set.size
    }
    return total
  }
}

function createTarget(innerHeight = 800, height = 800, offsetTop = 0) {
  const visualViewport = new FakeVisualViewport(height, offsetTop)
  const setProperty = vi.fn()
  const target: ViewportTarget = {
    innerHeight,
    visualViewport,
    documentElement: { style: { setProperty } },
  }
  return { target, visualViewport, setProperty }
}

describe('readViewportMetrics', () => {
  it('reports no keyboard when the visible viewport matches the layout viewport', () => {
    expect(readViewportMetrics(createTarget().target)).toEqual({ height: 800, offsetTop: 0, keyboardInset: 0, keyboardOpen: false })
  })

  it('reports the keyboard inset when the visible viewport shrinks', () => {
    const { target } = createTarget(800, 520, 12)
    expect(readViewportMetrics(target)).toEqual({ height: 520, offsetTop: 12, keyboardInset: 268, keyboardOpen: true })
  })

  it('ignores small changes such as the browser toolbar collapsing', () => {
    const { target } = createTarget(800, 800 - KEYBOARD_THRESHOLD + 1)
    expect(readViewportMetrics(target).keyboardOpen).toBe(false)
  })

  it('falls back to the layout viewport without visualViewport support', () => {
    const { target } = createTarget(640)
    expect(readViewportMetrics({ ...target, visualViewport: null })).toEqual({ height: 640, offsetTop: 0, keyboardInset: 0, keyboardOpen: false })
  })
})

describe('ViewportStore', () => {
  it('writes the visible viewport into CSS variables', () => {
    const { target, setProperty } = createTarget(800, 800)
    new ViewportStore(target)
    expect(setProperty).toHaveBeenCalledWith(VIEWPORT_HEIGHT_VARIABLE, '800px')
    expect(setProperty).toHaveBeenCalledWith(VIEWPORT_TOP_VARIABLE, '0px')
  })

  it('publishes a snapshot only when the keyboard opens or closes', () => {
    const { target, visualViewport, setProperty } = createTarget(800, 800)
    const store = new ViewportStore(target)
    const listener = vi.fn()
    store.subscribe(listener)
    const stop = store.start()

    visualViewport.height = 480
    visualViewport.emit('resize')
    expect(store.getSnapshot().keyboardOpen).toBe(true)
    expect(listener).toHaveBeenCalledTimes(1)
    expect(setProperty).toHaveBeenCalledWith(VIEWPORT_HEIGHT_VARIABLE, '480px')

    visualViewport.height = 440
    visualViewport.emit('resize')
    expect(listener).toHaveBeenCalledTimes(1)

    visualViewport.height = 800
    visualViewport.emit('resize')
    expect(store.getSnapshot().keyboardOpen).toBe(false)
    expect(listener).toHaveBeenCalledTimes(2)

    stop()
    expect(visualViewport.listenerCount()).toBe(0)
  })

  it('keeps tracking until the last consumer stops', () => {
    const { target, visualViewport } = createTarget()
    const store = new ViewportStore(target)
    const stopFirst = store.start()
    const stopSecond = store.start()

    stopFirst()
    expect(visualViewport.listenerCount()).toBe(2)

    stopSecond()
    expect(visualViewport.listenerCount()).toBe(0)
  })
})
