import { useState } from 'react'
import { Download, Eye, File, Image as ImageIcon, Music } from 'lucide-react'

import { buttonVariants, IconButton } from '@/components/ui'
import { cn } from '@/lib/utils'
import type { Media } from '@/types/contract'
import { formatBytes, mediaKind } from './modality'
import { MediaPreviewDialog } from './MediaPreviewDialog'
import { mediaUrl, previewUrl } from './urls'
import type { AttachmentPreviewDescriptor } from './types'
import './media.css'

export interface MediaListProps {
  medias: readonly Media[]
  className?: string
}

function mediaName(media: Media): string {
  return `附件 ${media.id}`
}

function MediaThumbnail({ media }: { media: Media }) {
  const kind = mediaKind(media.mime)
  const thumbnail = media.hasPreview ? previewUrl(media.id) : null

  if (kind === 'image') {
    if (thumbnail) {
      return <img src={thumbnail} alt={`${mediaName(media)} 预览`} loading="lazy" />
    }
    return <ImageIcon className="media-thumbnail-icon" aria-hidden="true" />
  }
  if (kind === 'video') {
    return <video className="media-thumbnail-video" src={mediaUrl(media.id)} muted playsInline preload="metadata" aria-hidden="true" />
  }
  if (kind === 'audio') {
    return <Music className="media-thumbnail-icon" aria-hidden="true" />
  }
  return <File className="media-thumbnail-icon" aria-hidden="true" />
}

function MediaItem({ media, onPreview }: { media: Media; onPreview: (preview: AttachmentPreviewDescriptor) => void }) {
  const name = mediaName(media)
  const original = mediaUrl(media.id)
  const typeLabel = media.mime ? (media.mime.split('/').pop()?.toUpperCase() ?? 'FILE') : 'FILE'

  const openPreview = () => {
    onPreview({
      name,
      mime: media.mime || 'application/octet-stream',
      size: media.size,
      url: original,
      revokeOnClose: false,
    })
  }

  return (
    <article className="media-item" data-media-id={media.id}>
      <button type="button" className="media-thumbnail" onClick={openPreview} title={`预览 ${name}`} aria-label={`预览${name}`}>
        <MediaThumbnail media={media} />
        <span className="media-thumbnail-type">{typeLabel}</span>
        <span className="media-preview-overlay" aria-hidden="true">
          <Eye />
          点击预览
        </span>
      </button>
      <div className="media-file-row">
        <div className="media-file-copy">
          <strong title={media.mime}>{media.mime || '未知类型'}</strong>
          <small>{formatBytes(media.size)}</small>
        </div>
        <IconButton label={`预览 ${name}`} tooltip={false} onClick={openPreview}>
          <Eye />
        </IconButton>
        <a className={buttonVariants({ variant: 'ghost', size: 'icon-sm' })} href={original} download={media.id} aria-label={`下载 ${name}`} title={`下载 ${name}`}>
          <Download aria-hidden="true" />
        </a>
      </div>
    </article>
  )
}

/**
 * 展示消息中的历史媒体。
 *
 * 图片缩略图直接使用 `GET /blob/get-preview/{id}`；预览对话框与下载使用
 * `GET /blob/get-media/{id}` 原始文件。
 */
export function MediaList({ medias, className }: MediaListProps) {
  const [preview, setPreview] = useState<AttachmentPreviewDescriptor | null>(null)

  if (medias.length === 0) return null

  return (
    <>
      <div className={cn('media-list', className)} aria-label="消息附件">
        {medias.map((media) => (
          <MediaItem key={media.id} media={media} onPreview={setPreview} />
        ))}
      </div>
      <MediaPreviewDialog preview={preview} onClose={() => setPreview(null)} />
    </>
  )
}
