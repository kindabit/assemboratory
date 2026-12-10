/**
 * Object URL 辅助函数。
 *
 * 后续 `@/lib/api` 提供统一的 blob URL helper 后，这里可以改为直接 re-export。
 * 当前实现保持 feature 自包含，并对 jsdom / 非浏览器环境做降级：
 * 没有 `URL.createObjectURL` 时返回 `null`，不影响附件上传本身。
 */
export function createBlobUrl(blob: Blob, mime?: string): string | null {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') {
    return null
  }
  const typed =
    !mime || !blob.type || blob.type === mime
      ? blob
      : blob.slice(0, blob.size, mime)
  return URL.createObjectURL(typed)
}

export function revokeBlobUrl(url: string | null | undefined): void {
  if (!url) return
  if (typeof URL === 'undefined' || typeof URL.revokeObjectURL !== 'function') {
    return
  }
  URL.revokeObjectURL(url)
}
