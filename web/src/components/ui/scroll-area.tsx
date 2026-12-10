import * as React from 'react'
import { ScrollArea as Primitive } from '@base-ui/react/scroll-area'
import { cn } from '@/lib/utils'

export function ScrollArea({ className, children, ...props }: React.ComponentProps<typeof Primitive.Root>) {
  return (
    <Primitive.Root className={cn('relative overflow-hidden', className)} {...props}>
      <Primitive.Viewport className="size-full rounded-[inherit]">{children}</Primitive.Viewport>
      <ScrollBar />
      <Primitive.Corner />
    </Primitive.Root>
  )
}

export function ScrollBar({ className, orientation = 'vertical', ...props }: React.ComponentProps<typeof Primitive.Scrollbar>) {
  return (
    <Primitive.Scrollbar orientation={orientation} className={cn('flex touch-none p-0.5 select-none', orientation === 'vertical' ? 'h-full w-2' : 'h-2 flex-col', className)} {...props}>
      <Primitive.Thumb className="relative flex-1 rounded-full bg-input" />
    </Primitive.Scrollbar>
  )
}
