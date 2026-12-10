/**
 * 媒体功能的运行时类型。`Agent` / `Provider` / `Model` / `Media` 等后端 DTO
 * 直接从 `@/types/contract` 引入，这里只放 feature 自己的状态。
 */

export type MediaKind = 'image' | 'video' | 'audio' | 'file'

export type PendingAttachmentStatus = 'preparing' | 'ready' | 'error'

/**
 * 待发送附件。`media` 是最终上传的原始 Blob，`preview` 是可选的上传用 WebP
 * 预览 Blob；`previewUrl` 是浏览器内用于缩略图/预览的 Object URL，必须在
 * 移除附件、发送成功或组件卸载时 revoke。
 */
export interface PendingAttachment {
  id: string
  file: File
  media: Blob
  preview: Blob | null
  previewUrl: string | null
  status: PendingAttachmentStatus
  /** 非阻塞的附件级提示，例如 WebP 预览生成失败。 */
  error?: string
}

export interface AttachmentPreviewDescriptor {
  name: string
  mime: string
  size: number
  url: string
  /** 待发送附件的临时 Object URL 需要在关闭预览时释放。 */
  revokeOnClose?: boolean
}
