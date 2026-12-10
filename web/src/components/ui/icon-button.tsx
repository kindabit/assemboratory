import type { ReactNode } from 'react'
import { Button, type ButtonProps } from './button'
import { Tooltip, TooltipContent, TooltipTrigger } from './tooltip'

export interface IconButtonProps extends ButtonProps {
  /** 无障碍名称，同时作为默认的提示文字。 */
  label: string
  /** 提示文字；省略时使用 `label`，传 `false` 不显示提示。 */
  tooltip?: ReactNode | false
  side?: 'top' | 'right' | 'bottom' | 'left'
}

/** 只有图标的按钮：自带无障碍名称与悬停提示。 */
export function IconButton({ label, tooltip, side = 'bottom', variant = 'ghost', size = 'icon-sm', children, ...props }: IconButtonProps) {
  if (tooltip === false) {
    return (
      <Button variant={variant} size={size} aria-label={label} {...props}>
        {children}
      </Button>
    )
  }
  return (
    <Tooltip>
      <TooltipTrigger render={<Button variant={variant} size={size} aria-label={label} {...props} />}>
        {children}
      </TooltipTrigger>
      <TooltipContent side={side}>{tooltip ?? label}</TooltipContent>
    </Tooltip>
  )
}
