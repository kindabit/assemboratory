import { listDirectory } from '@/lib/api'
import { useAsyncResource } from '@/lib/useAsyncResource'
import type { DirectoryListing } from '@/types/contract'

export interface DirectoryListingResource {
  listing: DirectoryListing | null
  loading: boolean
  error: string | null
  reload(): void
}

/**
 * 读取一个目录。`path` 为 `null` 时从文件系统根（Windows 盘符列表 / 其他平台 `/`）开始。
 * 切换目录期间保留上一次的列表，由调用方决定是否禁用点击。
 */
export function useDirectoryListing(path: string | null, enabled = true): DirectoryListingResource {
  const { data, loading, error, reload } = useAsyncResource(() => listDirectory(path), String(path), { enabled })
  return { listing: data, loading, error, reload }
}
