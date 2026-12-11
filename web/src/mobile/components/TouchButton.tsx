import type { ButtonHTMLAttributes, ReactNode } from 'react'

import { Spinner } from '@/components/ui'
import { cn } from '@/lib/utils'

export type TouchButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger'

export interface TouchButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: TouchButtonVariant
  /** 撑满父容器宽度。 */
  block?: boolean
  /** 加载中：禁用并显示旋转指示。 */
  loading?: boolean
}

/** 触控尺寸的按钮；桌面端的 `Button` 尺寸偏小，移动端单独提供。 */
export function TouchButton({ variant = 'secondary', block = false, loading = false, disabled, className, children, type = 'button', ...props }: TouchButtonProps) {
  return (
    <button type={type} className={cn('m-btn', `m-btn--${variant}`, block && 'm-btn--block', className)} disabled={disabled === true || loading} {...props}>
      {loading ? <Spinner /> : null}
      {children}
    </button>
  )
}

export interface TouchIconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** 无障碍名称。 */
  label: string
  /** 开启态，例如“已进入全屏”；传入后按钮带 `aria-pressed`。 */
  active?: boolean
  children: ReactNode
}

/** 只有图标的触控按钮，最小点击区域 44px。 */
export function TouchIconButton({ label, active, className, children, type = 'button', ...props }: TouchIconButtonProps) {
  return (
    <button type={type} className={cn('m-icon-btn', active === true && 'is-active', className)} aria-label={label} aria-pressed={active} {...props}>
      {children}
    </button>
  )
}
