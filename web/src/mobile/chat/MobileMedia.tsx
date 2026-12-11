import { useState } from 'react'
import { Download, File, Image as ImageIcon, Music } from 'lucide-react'

import { formatBytes, mediaKind, mediaUrl, previewKind, previewUrl } from '@/features/media'
import { BottomSheet } from '@/mobile/components/BottomSheet'
import { TouchButton } from '@/mobile/components/TouchButton'
import type { Media } from '@/types/contract'

function mediaName(media: Media): string {
  return `附件 ${media.id}`
}

function typeLabel(media: Media): string {
  return media.mime ? (media.mime.split('/').pop()?.toUpperCase() ?? 'FILE') : 'FILE'
}

function MediaThumb({ media, onOpen }: { media: Media; onOpen(): void }) {
  const kind = mediaKind(media.mime)
  const name = mediaName(media)

  return (
    <button type="button" className="m-media__thumb" onClick={onOpen} aria-label={`预览${name}`}>
      {kind === 'image' ? (
        <img src={media.hasPreview ? previewUrl(media.id) : mediaUrl(media.id)} alt={`${name} 缩略图`} loading="lazy" />
      ) : kind === 'video' ? (
        <video src={mediaUrl(media.id)} muted playsInline preload="metadata" aria-hidden="true" />
      ) : kind === 'audio' ? (
        <Music aria-hidden="true" />
      ) : (
        <File aria-hidden="true" />
      )}
      <span className="m-media__type">{typeLabel(media)}</span>
    </button>
  )
}

/** 消息里的历史媒体：缩略图点按后在底部面板里预览。 */
export function MobileMediaList({ medias }: { medias: readonly Media[] }) {
  const [preview, setPreview] = useState<Media | null>(null)

  if (medias.length === 0) return null

  return (
    <>
      <div className="m-media" aria-label="消息附件">
        {medias.map((media) => (
          <MediaThumb key={media.id} media={media} onOpen={() => setPreview(media)} />
        ))}
      </div>
      <MediaPreviewSheet media={preview} onClose={() => setPreview(null)} />
    </>
  )
}

function MediaPreviewSheet({ media, onClose }: { media: Media | null; onClose(): void }) {
  const kind = media ? previewKind(media.mime) : 'unsupported'
  const original = media ? mediaUrl(media.id) : ''

  return (
    <BottomSheet
      open={media !== null}
      onOpenChange={(open) => {
        if (!open) onClose()
      }}
      title="附件预览"
      description={media ? `${mediaName(media)} · ${media.mime || '未知类型'} · ${formatBytes(media.size)}` : undefined}
      footer={
        media ? (
          <>
            <a className="m-btn m-btn--secondary" href={original} download={media.id}>
              <Download aria-hidden="true" />
              下载
            </a>
            <TouchButton variant="primary" onClick={onClose}>
              关闭
            </TouchButton>
          </>
        ) : undefined
      }
    >
      {media ? (
        <div className="m-media-preview">
          {kind === 'image' ? <img src={original} alt={mediaName(media)} /> : null}
          {kind === 'video' ? <video src={original} controls playsInline /> : null}
          {kind === 'audio' ? <audio src={original} controls /> : null}
          {kind === 'embedded' || kind === 'unsupported' ? (
            <p className="m-hint-text">
              <ImageIcon aria-hidden="true" className="m-media-preview__icon" />
              此类型无法内嵌预览，可以下载后使用本地应用查看。
            </p>
          ) : null}
        </div>
      ) : null}
    </BottomSheet>
  )
}
