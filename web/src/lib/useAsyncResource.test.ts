import { describe, expect, it, vi } from 'vitest'
import { act, renderHook, waitFor } from '@testing-library/react'

import { useAsyncResource } from './useAsyncResource'

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

describe('useAsyncResource', () => {
  it('loads once on mount and exposes the data', async () => {
    const load = vi.fn(async () => 'value')
    const { result } = renderHook(() => useAsyncResource(load, 'a'))

    expect(result.current.loading).toBe(true)
    await waitFor(() => expect(result.current.loading).toBe(false))
    expect(result.current.data).toBe('value')
    expect(result.current.error).toBeNull()
    expect(load).toHaveBeenCalledTimes(1)
  })

  it('reloads when the key changes and ignores stale responses', async () => {
    const first = deferred<string>()
    const second = deferred<string>()
    const load = vi.fn((key: string) => (key === 'a' ? first.promise : second.promise))
    const { result, rerender } = renderHook(({ key }) => useAsyncResource(() => load(key), key), { initialProps: { key: 'a' } })

    rerender({ key: 'b' })
    expect(result.current.loading).toBe(true)

    second.resolve('b')
    await waitFor(() => expect(result.current.data).toBe('b'))

    first.resolve('a')
    await waitFor(() => expect(result.current.loading).toBe(false))
    expect(result.current.data).toBe('b')
  })

  it('keeps the previous data while reloading and reports errors', async () => {
    const load = vi
      .fn<(key: string) => Promise<string>>()
      .mockResolvedValueOnce('first')
      .mockRejectedValueOnce(new Error('boom'))
    const { result, rerender } = renderHook(({ key }) => useAsyncResource(() => load(key), key), { initialProps: { key: 'a' } })

    await waitFor(() => expect(result.current.data).toBe('first'))
    rerender({ key: 'b' })
    expect(result.current.loading).toBe(true)
    expect(result.current.data).toBe('first')

    await waitFor(() => expect(result.current.loading).toBe(false))
    expect(result.current.error).toBe('boom')
    expect(result.current.data).toBe('first')
  })

  it('reloads the same key on demand and allows local updates', async () => {
    const load = vi.fn(async () => 'value')
    const { result } = renderHook(() => useAsyncResource(load, 'a'))
    await waitFor(() => expect(result.current.loading).toBe(false))

    act(() => result.current.reload())
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2))

    act(() => result.current.setData(() => 'local'))
    expect(result.current.data).toBe('local')
  })

  it('does not load while disabled and starts fresh when re-enabled', async () => {
    const load = vi.fn(async () => 'value')
    const { result, rerender } = renderHook(({ enabled }) => useAsyncResource(load, 'a', { enabled }), { initialProps: { enabled: false } })

    expect(load).not.toHaveBeenCalled()
    expect(result.current.loading).toBe(false)

    rerender({ enabled: true })
    expect(result.current.loading).toBe(true)
    await waitFor(() => expect(result.current.data).toBe('value'))

    rerender({ enabled: false })
    expect(result.current.data).toBeNull()
    expect(result.current.loading).toBe(false)
  })

  it('keeps data and reloads on re-enable with resetWhenDisabled: false', async () => {
    const load = vi.fn(async () => 'value')
    const { result, rerender } = renderHook(({ enabled }) => useAsyncResource(load, 'a', { enabled, resetWhenDisabled: false }), { initialProps: { enabled: true } })
    await waitFor(() => expect(result.current.data).toBe('value'))

    rerender({ enabled: false })
    expect(result.current.data).toBe('value')

    rerender({ enabled: true })
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2))
    expect(result.current.data).toBe('value')
  })

  it('skips the reload on re-enable when reloadOnEnable is false', async () => {
    const load = vi.fn(async () => 'value')
    const options = { resetWhenDisabled: false, reloadOnEnable: false }
    const { result, rerender } = renderHook(({ enabled }) => useAsyncResource(load, 'a', { ...options, enabled }), { initialProps: { enabled: true } })
    await waitFor(() => expect(result.current.data).toBe('value'))

    rerender({ enabled: false })
    rerender({ enabled: true })
    expect(result.current.loading).toBe(false)
    expect(result.current.data).toBe('value')
    expect(load).toHaveBeenCalledTimes(1)

    // 显式重试仍然会请求。
    act(() => result.current.reload())
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2))
  })
})
