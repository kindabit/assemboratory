import * as React from 'react'
import { Loader2 } from 'lucide-react'
import { cn } from '@/lib/utils'

/** 统一的加载指示。整站只有这一种旋转动画。 */
export function Spinner({ className, ...props }: React.ComponentProps<typeof Loader2>) {
  return <Loader2 className={cn('size-4 shrink-0 animate-spin', className)} aria-hidden="true" {...props} />
}
