import * as React from 'react'
import { Tooltip as Primitive } from '@base-ui/react/tooltip'
import { cn } from '@/lib/utils'

export const TooltipProvider = Primitive.Provider
export const Tooltip = Primitive.Root
export const TooltipTrigger = Primitive.Trigger

type TooltipContentProps = React.ComponentProps<typeof Primitive.Popup> &
  Pick<React.ComponentProps<typeof Primitive.Positioner>, 'align' | 'alignOffset' | 'side' | 'sideOffset'>

export function TooltipContent({ className, align = 'center', alignOffset = 0, side = 'top', sideOffset = 6, ...props }: TooltipContentProps) {
  return (
    <Primitive.Portal>
      <Primitive.Positioner align={align} alignOffset={alignOffset} side={side} sideOffset={sideOffset} className="isolate z-50">
        <Primitive.Popup
          className={cn('z-50 max-w-64 rounded-md border bg-popover px-2.5 py-1.5 text-xs leading-relaxed text-popover-foreground shadow-[var(--shadow-pop)]', className)}
          {...props}
        />
      </Primitive.Positioner>
    </Primitive.Portal>
  )
}
