import type { ReactNode } from 'react'
import { Dialog } from '@base-ui/react/dialog'

import { TouchButton } from './TouchButton'

export interface BottomSheetProps {
  open: boolean
  onOpenChange(open: boolean): void
  title: ReactNode
  description?: ReactNode
  children?: ReactNode
  footer?: ReactNode
}

/**
 * 底部面板：移动端的菜单、选择器与确认框都用它。
 *
 * 面板定位在可见视口底部（而不是布局视口），所以输入法弹出时也不会被遮住。
 * 焦点管理、背景惰化与 Esc 关闭由 Base UI 的 Dialog 负责。
 */
export function BottomSheet({ open, onOpenChange, title, description, children, footer }: BottomSheetProps) {
  return (
    <Dialog.Root open={open} onOpenChange={(next) => onOpenChange(next)}>
      <Dialog.Portal>
        <Dialog.Backdrop className="m-sheet-backdrop" />
        <Dialog.Viewport className="m-sheet-viewport">
          <Dialog.Popup className="m-sheet">
            <span className="m-sheet__grabber" aria-hidden="true" />
            <Dialog.Title className="m-sheet__title">{title}</Dialog.Title>
            {description ? <Dialog.Description className="m-sheet__description">{description}</Dialog.Description> : null}
            {children ? <div className="m-sheet__body">{children}</div> : null}
            {footer ? <div className="m-sheet__footer">{footer}</div> : null}
          </Dialog.Popup>
        </Dialog.Viewport>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

export interface ConfirmSheetProps {
  open: boolean
  onOpenChange(open: boolean): void
  title: ReactNode
  description?: ReactNode
  confirmLabel: string
  cancelLabel?: string
  /** 破坏性操作使用危险色调。 */
  danger?: boolean
  busy?: boolean
  onConfirm(): void
}

/** 底部确认面板：取消在左、主操作在右。 */
export function ConfirmSheet({ open, onOpenChange, title, description, confirmLabel, cancelLabel = '取消', danger = false, busy = false, onConfirm }: ConfirmSheetProps) {
  return (
    <BottomSheet
      open={open}
      onOpenChange={onOpenChange}
      title={title}
      description={description}
      footer={
        <>
          <TouchButton variant="ghost" disabled={busy} onClick={() => onOpenChange(false)}>
            {cancelLabel}
          </TouchButton>
          <TouchButton variant={danger ? 'danger' : 'primary'} loading={busy} onClick={onConfirm}>
            {confirmLabel}
          </TouchButton>
        </>
      }
    />
  )
}
