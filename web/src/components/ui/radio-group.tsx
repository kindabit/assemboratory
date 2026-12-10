import * as React from 'react'
import { RadioGroup as Primitive } from 'radix-ui'
import { Circle } from 'lucide-react'
import { cn } from '@/lib/utils'

export const RadioGroup = Primitive.Root
export function RadioGroupItem({ className, ...props }: React.ComponentProps<typeof Primitive.Item>) {
  return <Primitive.Item className={cn('aspect-square size-4 shrink-0 rounded-full border border-input text-primary outline-none focus-visible:ring-2 focus-visible:ring-ring', className)} {...props}><Primitive.Indicator className="flex items-center justify-center"><Circle className="size-2.5 fill-current" /></Primitive.Indicator></Primitive.Item>
}
