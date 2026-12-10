import * as React from 'react'
import { Tooltip as Primitive } from '@base-ui/react/tooltip'
import { cn } from '@/lib/utils'

export const TooltipProvider = Primitive.Provider
export const Tooltip = Primitive.Root
export const TooltipTrigger = Primitive.Trigger

type TooltipContentProps = React.ComponentProps<typeof Primitive.Popup> & Pick<React.ComponentProps<typeof Primitive.Positioner>, 'align' | 'alignOffset' | 'side' | 'sideOffset'>

export function TooltipContent({ className, align = 'center', alignOffset = 0, side = 'top', sideOffset = 5, ...props }: TooltipContentProps) {
  return (
    <Primitive.Portal>
      <Primitive.Positioner align={align} alignOffset={alignOffset} side={side} sideOffset={sideOffset} className="isolate z-50">
        <Primitive.Popup className={cn('z-50 rounded-md bg-foreground px-3 py-1.5 text-xs text-background shadow-md', className)} {...props} />
      </Primitive.Positioner>
    </Primitive.Portal>
  )
}
