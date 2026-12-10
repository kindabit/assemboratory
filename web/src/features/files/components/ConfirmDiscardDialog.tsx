import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'

export type DiscardIntent =
  | { kind: 'close' }
  | { kind: 'open'; path: string }
  | { kind: 'reload'; path: string }

interface ConfirmDiscardDialogProps {
  intent: DiscardIntent | null
  actionLabel: string
  onCancel(): void
  onConfirm(): void
}

export function ConfirmDiscardDialog({
  intent,
  actionLabel,
  onCancel,
  onConfirm,
}: ConfirmDiscardDialogProps) {
  return (
    <Dialog
      open={intent !== null}
      onOpenChange={(open) => {
        if (!open) {
          onCancel()
        }
      }}
    >
      <DialogContent showCloseButton={false} className="files-confirm-dialog">
        <DialogHeader>
          <DialogTitle>放弃未保存的修改？</DialogTitle>
          <DialogDescription>
            当前文件有未保存的修改。{actionLabel}将丢弃这些修改，是否继续？
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={onCancel}>
            继续编辑
          </Button>
          <Button variant="destructive" onClick={onConfirm}>
            放弃修改
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
