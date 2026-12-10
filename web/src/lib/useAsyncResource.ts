import { useCallback, useEffect, useRef, useState } from 'react'
import { errorMessage } from './errors'

export interface AsyncResource<T> {
  data: T | null
  /** 请求失败时的错误文本；成功或尚未请求时为 null。 */
  error: string | null
  loading: boolean
  /** 用相同的 `key` 重新请求一次。 */
  reload(): void
  /** 直接改写当前数据，用于保存、删除之后的本地更新。 */
  setData(updater: (previous: T | null) => T | null): void
}

interface AsyncResourceState<T> {
  /** 最近一次已结束的请求标识；与当前标识不同即表示仍在加载。 */
  settledKey: string | null
  data: T | null
  error: string | null
}

const INITIAL_STATE: AsyncResourceState<never> = { settledKey: null, data: null, error: null }

export interface AsyncResourceOptions {
  /** 为 false 时不发起请求。默认 true。 */
  enabled?: boolean
  /** 为 false 时停用期间保留已有数据。默认 true。 */
  resetWhenDisabled?: boolean
  /**
   * 再次启用时是否强制重新请求。默认 true。
   * 为 false 时，只有当前 `key` 还没有结果才会请求（例如目录树折叠后再展开）。
   */
  reloadOnEnable?: boolean
}

/**
 * 读取异步资源：加载状态、错误、过期响应丢弃与重试都由这里统一处理。
 *
 * `key` 标识“请求什么”，变化时重新加载；`load` 只在 `key` 变化、重新启用或
 * 调用 `reload()` 时执行，不随组件重渲染重新请求。加载期间保留上一次的数据，
 * 因此调用方可以在刷新时继续展示旧内容。
 */
export function useAsyncResource<T>(
  load: () => Promise<T>,
  key: string,
  options: AsyncResourceOptions = {},
): AsyncResource<T> {
  const { enabled = true, resetWhenDisabled = true, reloadOnEnable = true } = options
  const loadRef = useRef(load)
  useEffect(() => {
    loadRef.current = load
  })

  const [reloadToken, setReloadToken] = useState(0)
  const [state, setState] = useState<AsyncResourceState<T>>(INITIAL_STATE)
  if (!enabled && resetWhenDisabled && state.settledKey !== null) {
    // 渲染期重置：重新启用时一定会重新加载，而不是先展示上一次的旧数据。
    setState(INITIAL_STATE)
  }

  const currentKey = enabled ? `${reloadToken}:${key}` : null
  const shouldLoad = currentKey !== null && (reloadOnEnable || state.settledKey !== currentKey)
  useEffect(() => {
    if (!shouldLoad) {
      return
    }
    let active = true
    loadRef.current().then(
      (data) => {
        if (active) {
          setState({ settledKey: currentKey, data, error: null })
        }
      },
      (error: unknown) => {
        if (active) {
          setState((previous) => ({ settledKey: currentKey, data: previous.data, error: errorMessage(error) }))
        }
      },
    )
    return () => {
      active = false
    }
  }, [currentKey, shouldLoad])

  const reload = useCallback(() => {
    setReloadToken((token) => token + 1)
  }, [])

  const setData = useCallback((updater: (previous: T | null) => T | null) => {
    setState((previous) => ({ ...previous, data: updater(previous.data) }))
  }, [])

  return {
    data: state.data,
    error: state.error,
    loading: enabled && state.settledKey !== currentKey,
    reload,
    setData,
  }
}
