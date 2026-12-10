import { cn } from '@/lib/utils'

export type StatusTone = 'idle' | 'active' | 'warning' | 'error'

const TONE_CLASSES: Record<StatusTone, string> = {
  idle: 'bg-muted-foreground/55',
  active:
    'bg-success shadow-[0_0_0_3px_color-mix(in_srgb,var(--success)_16%,transparent),0_0_10px_color-mix(in_srgb,var(--success)_40%,transparent)]',
  warning: 'bg-warning shadow-[0_0_0_3px_color-mix(in_srgb,var(--warning)_14%,transparent)]',
  error: 'bg-destructive shadow-[0_0_0_3px_color-mix(in_srgb,var(--destructive)_14%,transparent)]',
}

export interface StatusDotProps {
  tone: StatusTone
  /** 等待中的状态可以轻微呼吸。 */
  pulse?: boolean
  className?: string
}

/** 状态光点：颜色之外还带一圈很淡的光晕，含义始终由旁边的文字或提示承担。 */
export function StatusDot({ tone, pulse = false, className }: StatusDotProps) {
  return <span aria-hidden="true" className={cn('size-1.5 shrink-0 rounded-full', TONE_CLASSES[tone], pulse && 'animate-pulse', className)} />
}
