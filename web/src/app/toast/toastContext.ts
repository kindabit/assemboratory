import { createContext, useContext } from 'react'

export interface ToastItem {
  id: number
  message: string
  error: boolean
}

export interface ToastActions {
  /** 弹出一条通知；错误通知停留更久。 */
  notify(message: string, error?: boolean): void
  dismiss(id: number): void
}

/** 操作在生命周期内保持稳定，订阅它的组件不会因为通知列表变化而重渲染。 */
export const ToastActionsContext = createContext<ToastActions | null>(null)
export const ToastItemsContext = createContext<readonly ToastItem[]>([])

export function useToast(): ToastActions {
  const value = useContext(ToastActionsContext)
  if (value === null) {
    throw new Error('useToast 必须在 ToastProvider 内使用')
  }
  return value
}

export function useToastItems(): readonly ToastItem[] {
  return useContext(ToastItemsContext)
}
