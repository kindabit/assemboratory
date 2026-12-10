import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'

import { ToastActionsContext, ToastItemsContext, type ToastActions, type ToastItem } from './toastContext'

const MAX_VISIBLE_TOASTS = 4
const SUCCESS_DURATION_MS = 3_500
const ERROR_DURATION_MS = 7_000

/** 管理通知列表与自动消失的定时器。 */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([])
  const sequence = useRef(0)
  const timers = useRef(new Map<number, number>())

  const dismiss = useCallback((id: number) => {
    const timer = timers.current.get(id)
    if (timer !== undefined) {
      window.clearTimeout(timer)
    }
    timers.current.delete(id)
    setToasts((items) => items.filter((item) => item.id !== id))
  }, [])

  const notify = useCallback(
    (message: string, error = false) => {
      sequence.current += 1
      const id = sequence.current
      setToasts((items) => [...items.slice(-(MAX_VISIBLE_TOASTS - 1)), { id, message, error }])
      timers.current.set(id, window.setTimeout(() => dismiss(id), error ? ERROR_DURATION_MS : SUCCESS_DURATION_MS))
    },
    [dismiss],
  )

  useEffect(
    () => () => {
      for (const timer of timers.current.values()) {
        window.clearTimeout(timer)
      }
    },
    [],
  )

  const actions = useMemo<ToastActions>(() => ({ notify, dismiss }), [notify, dismiss])

  return (
    <ToastActionsContext.Provider value={actions}>
      <ToastItemsContext.Provider value={toasts}>{children}</ToastItemsContext.Provider>
    </ToastActionsContext.Provider>
  )
}
