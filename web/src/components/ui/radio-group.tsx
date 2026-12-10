import * as React from 'react'
import { RadioGroup as RadioGroupPrimitive } from '@base-ui/react/radio-group'
import { Radio as RadioPrimitive } from '@base-ui/react/radio'
import { Circle } from 'lucide-react'
import { cn } from '@/lib/utils'

export const RadioGroup = RadioGroupPrimitive

export function RadioGroupItem({ className, ...props }: React.ComponentProps<typeof RadioPrimitive.Root>) {
  return (
    <RadioPrimitive.Root
      className={cn(
        'flex aspect-square size-4 shrink-0 items-center justify-center rounded-full border border-input bg-background text-primary outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/75 data-checked:border-primary',
        className,
      )}
      {...props}
    >
      <RadioPrimitive.Indicator className="flex items-center justify-center">
        <Circle className="size-2.5 fill-current" />
      </RadioPrimitive.Indicator>
    </RadioPrimitive.Root>
  )
}
