import { CheckCircle2, CircleAlert, X } from 'lucide-react'

import { IconButton } from '@/components/ui'

import { useToast, useToastItems } from './toastContext'
import './toast.css'

/** 右下角的通知区域；没有通知时不渲染。 */
export function ToastRegion() {
  const items = useToastItems()
  const { dismiss } = useToast()

  if (items.length === 0) {
    return null
  }

  return (
    <div className="toast-region" aria-live="polite">
      {items.map((item) => (
        <div className={item.error ? 'toast toast--error' : 'toast'} key={item.id}>
          {item.error ? <CircleAlert aria-hidden="true" /> : <CheckCircle2 aria-hidden="true" />}
          <p>{item.message}</p>
          <IconButton label="关闭通知" tooltip={false} onClick={() => dismiss(item.id)}>
            <X />
          </IconButton>
        </div>
      ))}
    </div>
  )
}
