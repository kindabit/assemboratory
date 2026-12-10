import * as React from 'react'
import { Menu as Primitive } from '@base-ui/react/menu'
import { cn } from '@/lib/utils'

export const DropdownMenu = Primitive.Root
export const DropdownMenuTrigger = Primitive.Trigger
export const DropdownMenuGroup = Primitive.Group

export function DropdownMenuSeparator({ className, ...props }: React.ComponentProps<typeof Primitive.Separator>) {
  return <Primitive.Separator className={cn('my-1.5 h-px bg-border', className)} {...props} />
}

export function DropdownMenuLabel({ className, ...props }: React.ComponentProps<typeof Primitive.GroupLabel>) {
  return <Primitive.GroupLabel className={cn('px-2 py-1.5 text-xs font-medium text-muted-foreground', className)} {...props} />
}

type DropdownMenuContentProps = React.ComponentProps<typeof Primitive.Popup> &
  Pick<React.ComponentProps<typeof Primitive.Positioner>, 'align' | 'alignOffset' | 'side' | 'sideOffset'>

export function DropdownMenuContent({ className, align = 'center', alignOffset = 0, side = 'bottom', sideOffset = 5, ...props }: DropdownMenuContentProps) {
  return (
    <Primitive.Portal>
      <Primitive.Positioner align={align} alignOffset={alignOffset} side={side} sideOffset={sideOffset} className="isolate z-50 outline-none">
        <Primitive.Popup
          className={cn(
            'z-50 max-h-[var(--available-height)] min-w-44 origin-[var(--transform-origin)] overflow-y-auto rounded-lg border bg-popover p-1.5 text-popover-foreground shadow-[var(--shadow-pop)] outline-none transition-[opacity,scale] duration-100 data-starting-style:scale-95 data-starting-style:opacity-0 data-ending-style:scale-95 data-ending-style:opacity-0',
            className,
          )}
          {...props}
        />
      </Primitive.Positioner>
    </Primitive.Portal>
  )
}

export function DropdownMenuItem({ className, ...props }: React.ComponentProps<typeof Primitive.Item>) {
  return (
    <Primitive.Item
      className={cn(
        'relative flex cursor-default items-center gap-2 rounded-md px-2 py-2 text-sm outline-none select-none data-disabled:pointer-events-none data-disabled:opacity-45 data-highlighted:bg-accent data-highlighted:text-accent-foreground [&_svg]:size-4 [&_svg]:shrink-0 [&_svg]:text-muted-foreground',
        className,
      )}
      {...props}
    />
  )
}
