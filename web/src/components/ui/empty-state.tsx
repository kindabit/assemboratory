import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

export interface EmptyStateProps {
  icon?: ReactNode
  title: ReactNode
  description?: ReactNode
  /** 放在说明文字下方的操作按钮。 */
  children?: ReactNode
  className?: string
}

/** 空状态：柔和的光晕图标 + 标题 + 说明 + 可选操作。 */
export function EmptyState({ icon, title, description, children, className }: EmptyStateProps) {
  return (
    <div className={cn('flex flex-col items-center justify-center gap-3 px-6 py-12 text-center', className)}>
      {icon ? (
        <span className="grid size-12 place-items-center rounded-2xl border border-primary/30 bg-primary/10 text-star shadow-[var(--glow-star)] [&_svg]:size-5">
          {icon}
        </span>
      ) : null}
      <div className="grid gap-1.5">
        <h3 className="text-sm font-medium text-foreground">{title}</h3>
        {description ? <p className="max-w-sm text-xs leading-relaxed text-muted-foreground">{description}</p> : null}
      </div>
      {children}
    </div>
  )
}
