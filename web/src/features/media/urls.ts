/**
 * 媒体与预览的 GET 路径构造。
 * 统一复用共享 `@/lib/api` 的 `blobUrl`。
 */
import { blobUrl } from '@/lib/api'

export function mediaUrl(mediaId: string): string {
  return blobUrl(mediaId, false)
}

export function previewUrl(mediaId: string): string {
  return blobUrl(mediaId, true)
}
