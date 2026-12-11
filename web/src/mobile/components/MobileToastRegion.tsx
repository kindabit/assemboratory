import { CheckCircle2, CircleAlert, X } from 'lucide-react'

import { useToast, useToastItems } from '@/app/toast/toastContext'

import { TouchIconButton } from './TouchButton'

/** 顶部通知：定位在可见视口内，输入法弹出时也不会被遮住。 */
export function MobileToastRegion() {
  const items = useToastItems()
  const { dismiss } = useToast()

  if (items.length === 0) {
    return null
  }

  return (
    <div className="m-toasts" aria-live="polite">
      {items.map((item) => (
        <div className={item.error ? 'm-toast m-toast--error' : 'm-toast'} key={item.id}>
          {item.error ? <CircleAlert aria-hidden="true" /> : <CheckCircle2 aria-hidden="true" />}
          <p>{item.message}</p>
          <TouchIconButton label="关闭通知" onClick={() => dismiss(item.id)}>
            <X aria-hidden="true" />
          </TouchIconButton>
        </div>
      ))}
    </div>
  )
}
