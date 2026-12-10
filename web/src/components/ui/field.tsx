import { useId, type ReactNode } from 'react'
import { cn } from '@/lib/utils'
import { Label } from './label'

export interface FieldControlProps {
  /** 控件的 id，已经与标签关联。 */
  id: string
  /** 提示或错误文本的 id；没有文本时为 undefined。 */
  describedBy: string | undefined
  invalid: boolean
}

export interface FieldProps {
  label: ReactNode
  /** 控件下方的说明文字；有错误时错误优先显示。 */
  hint?: ReactNode
  error?: ReactNode
  className?: string
  /** 渲染控件；把 `id` / `describedBy` / `invalid` 透传给控件即可完成无障碍关联。 */
  children: (control: FieldControlProps) => ReactNode
}

/** 表单字段：标签 + 控件 + 提示/错误。 */
export function Field({ label, hint, error, className, children }: FieldProps) {
  const id = useId()
  const messageId = `${id}-message`
  const message = error ?? hint
  return (
    <div className={cn('grid gap-1.5', className)}>
      <Label htmlFor={id}>{label}</Label>
      {children({ id, describedBy: message ? messageId : undefined, invalid: Boolean(error) })}
      {message ? (
        <p id={messageId} className={cn('text-xs leading-relaxed', error ? 'text-destructive' : 'text-muted-foreground')}>
          {message}
        </p>
      ) : null}
    </div>
  )
}
