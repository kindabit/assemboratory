import { useEffect } from 'react'
import {
  Download,
  ExternalLink,
  FileQuestion,
  Music,
} from 'lucide-react'
import {
  Dialog,
  DialogBody,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { formatBytes } from './modality'
import { revokeBlobUrl } from './objectUrl'
import { previewKind } from './previewKind'
import type { AttachmentPreviewDescriptor } from './types'

export interface MediaPreviewDialogProps {
  /** `null` 表示关闭。 */
  preview: AttachmentPreviewDescriptor | null
  onClose: () => void
}

/**
 * 通用媒体预览对话框，同时服务于历史媒体和待发送附件。
 *
 * `preview.revokeOnClose` 为 true 时，关闭或替换预览会自动释放 Object URL。
 */
export function MediaPreviewDialog({ preview, onClose }: MediaPreviewDialogProps) {
  useEffect(() => {
    if (!preview?.revokeOnClose) return
    const url = preview.url
    return () => revokeBlobUrl(url)
  }, [preview])

  const kind = preview ? previewKind(preview.mime) : 'unsupported'

  return (
    <Dialog
      open={preview !== null}
      onOpenChange={(open) => {
        if (!open) onClose()
      }}
    >
      {preview && (
        <DialogContent className="media-preview-dialog" showCloseButton>
          <DialogHeader>
            <DialogTitle>附件预览</DialogTitle>
            <DialogDescription>
              {preview.name} · {preview.mime || '未知类型'} · {formatBytes(preview.size)}
            </DialogDescription>
          </DialogHeader>
          <DialogBody className="media-preview-body">
            {kind === 'image' && (
              <img className="media-preview-image" src={preview.url} alt={preview.name} />
            )}
            {kind === 'video' && (
              <video className="media-preview-video" src={preview.url} controls />
            )}
            {kind === 'audio' && (
              <div className="media-preview-audio">
                <span className="media-preview-audio-mark">
                  <Music aria-hidden="true" />
                </span>
                <p>{preview.name}</p>
                <audio src={preview.url} controls />
              </div>
            )}
            {kind === 'embedded' && (
              <iframe
                className="media-preview-frame"
                src={preview.url}
                title={preview.name}
              />
            )}
            {kind === 'unsupported' && (
              <div className="media-preview-unsupported">
                <span className="media-preview-file-mark">
                  <FileQuestion aria-hidden="true" />
                </span>
                <h3>此类型无法内嵌预览</h3>
                <p>可以在新窗口中尝试打开，或下载后使用本地应用查看。</p>
              </div>
            )}
          </DialogBody>
          <DialogFooter>
            <Button asChild variant="ghost">
              <a href={preview.url} target="_blank" rel="noreferrer">
                <ExternalLink aria-hidden="true" />
                新窗口打开
              </a>
            </Button>
            <Button asChild variant="ghost">
              <a href={preview.url} download={preview.name}>
                <Download aria-hidden="true" />
                下载
              </a>
            </Button>
            <DialogClose asChild>
              <Button>关闭</Button>
            </DialogClose>
          </DialogFooter>
        </DialogContent>
      )}
    </Dialog>
  )
}
