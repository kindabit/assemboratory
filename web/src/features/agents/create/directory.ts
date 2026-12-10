import type { DirectoryListing } from '@/types/contract'

/** 虚拟根（Windows 盘符列表 / 其他平台 `/` 的上一级）没有可展示的实际路径。 */
export const VIRTUAL_ROOT_LABEL = '选择磁盘或目录'

/** 当前浏览位置展示文本；null 表示尚未拿到第一个响应。 */
export function getLocationLabel(listing: DirectoryListing | null): string {
  if (!listing) return '正在读取目录…'
  return listing.currentPath ?? VIRTUAL_ROOT_LABEL
}

/**
 * “上级”按钮的目标路径。
 *
 * `canGoUp` 为 false 时不可用；Windows 盘符根的 `parentPath` 为 null，
 * 但仍然 `canGoUp`，此时传 null 会回到虚拟根（盘符列表）。
 */
export function getParentTarget(listing: DirectoryListing | null): {
  canGoUp: boolean
  path: string | null
} {
  if (!listing || !listing.canGoUp) return { canGoUp: false, path: null }
  return { canGoUp: true, path: listing.parentPath }
}

/** 只有拿到真实路径的目录才能被选为工作目录。 */
export function canSelectLocation(listing: DirectoryListing | null): boolean {
  return listing !== null && listing.currentPath !== null
}

/** 空目录 / 虚拟根没有可用磁盘。 */
export function isListingEmpty(listing: DirectoryListing | null): boolean {
  return listing !== null && listing.directories.length === 0 && listing.files.length === 0
}

export function getEmptyListingMessage(listing: DirectoryListing): string {
  return listing.currentPath === null ? '没有可用的磁盘。' : '此目录为空。'
}

/** 把任意抛出值转成可展示的错误文本。 */
export function formatDirectoryError(cause: unknown): string {
  if (cause instanceof Error && cause.message.trim() !== '') return cause.message
  if (typeof cause === 'string' && cause.trim() !== '') return cause
  return '读取目录失败，请重试。'
}
