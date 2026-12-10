import * as React from 'react'
import type { VariantProps } from 'class-variance-authority'
import { Button as ButtonPrimitive } from '@base-ui/react/button'
import { cn } from '@/lib/utils'
import { buttonVariants } from './button-variants'

export interface ButtonProps
  extends React.ComponentProps<typeof ButtonPrimitive>,
    VariantProps<typeof buttonVariants> {}

export function Button({ className, variant, size, type, render, nativeButton, ...props }: ButtonProps) {
  const isNativeButton = nativeButton ?? true
  return (
    <ButtonPrimitive
      type={isNativeButton ? (type ?? 'button') : type}
      render={render}
      nativeButton={nativeButton}
      className={cn(buttonVariants({ variant, size }), className)}
      {...props}
    />
  )
}
