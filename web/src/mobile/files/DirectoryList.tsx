import { ArrowUp, ChevronRight, FileText, Folder, HardDrive } from 'lucide-react'

import { Notice, Spinner } from '@/components/ui'
import { TouchButton } from '@/mobile/components/TouchButton'
import type { DirectoryListing } from '@/types/contract'
import './directory.css'

export interface DirectoryListProps {
  listing: DirectoryListing | null
  loading: boolean
  error: string | null
  onRetry(): void
  /** `null` 表示回到文件系统根。 */
  onOpenDirectory(path: string | null): void
  /** 不传时只显示文件夹（工作目录选择）。 */
  onOpenFile?: (path: string) => void
}

/** 单层目录列表：上级目录、文件夹与文件。读取新目录期间禁用点击，避免误点旧列表。 */
export function DirectoryList({ listing, loading, error, onRetry, onOpenDirectory, onOpenFile }: DirectoryListProps) {
  const openFile = onOpenFile
  const directories = listing?.directories ?? []
  const files = openFile ? (listing?.files ?? []) : []
  const empty = listing !== null && directories.length === 0 && files.length === 0

  return (
    <div className="m-dir">
      {error !== null ? (
        <Notice
          className="m-dir__notice"
          action={
            <TouchButton variant="ghost" onClick={onRetry}>
              重试
            </TouchButton>
          }
        >
          {error}
        </Notice>
      ) : null}

      {listing?.canGoUp ? (
        <button type="button" className="m-dir__row m-dir__row--up" disabled={loading} onClick={() => onOpenDirectory(listing.parentPath)}>
          <ArrowUp className="m-dir__icon" aria-hidden="true" />
          <span className="m-dir__name">上级目录</span>
        </button>
      ) : null}

      {directories.map((entry) => (
        <button key={entry.path} type="button" className="m-dir__row" disabled={loading} onClick={() => onOpenDirectory(entry.path)}>
          {listing?.currentPath === null ? <HardDrive className="m-dir__icon" aria-hidden="true" /> : <Folder className="m-dir__icon" aria-hidden="true" />}
          <span className="m-dir__name">{entry.name}</span>
          <ChevronRight className="m-dir__chevron" aria-hidden="true" />
        </button>
      ))}

      {files.map((entry) => (
        <button key={entry.path} type="button" className="m-dir__row m-dir__row--file" disabled={loading} onClick={() => openFile?.(entry.path)}>
          <FileText className="m-dir__icon" aria-hidden="true" />
          <span className="m-dir__name">{entry.name}</span>
        </button>
      ))}

      {loading ? (
        <p className="m-dir__status" role="status">
          <Spinner />
          正在读取目录…
        </p>
      ) : null}
      {!loading && error === null && empty ? <p className="m-dir__status">{listing.currentPath === null ? '没有可用的磁盘。' : '此目录为空。'}</p> : null}
    </div>
  )
}
