import * as React from 'react'
import { CircleAlert, Info, TriangleAlert } from 'lucide-react'
import { cn } from '@/lib/utils'

export type NoticeTone = 'error' | 'warning' | 'info'

const TONE_CLASSES: Record<NoticeTone, string> = {
  error: 'border-destructive/35 bg-destructive/8 text-destructive',
  warning: 'border-warning/30 bg-warning/8 text-warning',
  info: 'border-border bg-muted/60 text-muted-foreground',
}

const TONE_ICONS = {
  error: CircleAlert,
  warning: TriangleAlert,
  info: Info,
} as const

export interface NoticeProps extends React.ComponentProps<'div'> {
  tone?: NoticeTone
  /** 右侧的操作，例如“重试”。 */
  action?: React.ReactNode
  /** 覆盖默认图标；传 `false` 不显示图标。 */
  icon?: React.ReactNode | false
}

/**
 * 行内提示条。错误默认用 `role="alert"`，其余用 `role="status"`，
 * 调用方可以通过 `role` 覆盖。
 */
export function Notice({ tone = 'error', action, icon, children, className, role, ...props }: NoticeProps) {
  const Icon = TONE_ICONS[tone]
  return (
    <div
      role={role ?? (tone === 'error' ? 'alert' : 'status')}
      className={cn('flex items-start gap-2.5 rounded-lg border px-3.5 py-2.5 text-sm leading-relaxed', TONE_CLASSES[tone], className)}
      {...props}
    >
      {icon === false ? null : (icon ?? <Icon className="mt-0.5 size-4 shrink-0" aria-hidden="true" />)}
      <div className="min-w-0 flex-1">{children}</div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </div>
  )
}
