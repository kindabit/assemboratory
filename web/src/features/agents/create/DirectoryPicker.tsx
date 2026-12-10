import { useState } from 'react'
import { ChevronUp, FileText, Folder, HardDrive, RotateCcw } from 'lucide-react'

import { Button, Notice, Spinner } from '@/components/ui'
import { listDirectory } from '@/lib/api'
import { useAsyncResource } from '@/lib/useAsyncResource'
import { canSelectLocation, getEmptyListingMessage, getLocationLabel, getParentTarget, isListingEmpty } from './directory'
import './create-agent.css'

export interface DirectoryPickerProps {
  /** 已选工作目录，与正在浏览的目录完全独立。 */
  selectedPath: string | null
  /** 只有点击“选择当前目录”才会触发。 */
  onSelect: (path: string) => void
  disabled?: boolean
}

/**
 * 服务端目录选择器：从虚拟根开始，Windows 展示盘符，文件只展示不可选。
 * 快速切换目录时旧响应不会覆盖新目录。
 */
export function DirectoryPicker({ selectedPath, onSelect, disabled = false }: DirectoryPickerProps) {
  // null 表示虚拟根；进入目录只改变浏览位置，不会改变已选工作目录。
  const [path, setPath] = useState<string | null>(null)
  const { data: listing, loading, error, reload } = useAsyncResource(() => listDirectory(path), String(path))

  const parent = getParentTarget(listing)
  const selectable = canSelectLocation(listing)
  const empty = isListingEmpty(listing)
  const location = error !== null && listing === null ? '读取失败' : getLocationLabel(listing)

  return (
    <div className="directory-picker">
      <div className="directory-picker__toolbar">
        <code className="directory-picker__location" title={location}>
          {location}
        </code>
        <Button variant="outline" size="sm" type="button" onClick={() => setPath(parent.path)} disabled={disabled || loading || !parent.canGoUp}>
          <ChevronUp aria-hidden="true" />
          上级
        </Button>
        <Button
          size="sm"
          type="button"
          onClick={() => {
            if (listing?.currentPath) onSelect(listing.currentPath)
          }}
          disabled={disabled || loading || !selectable}
        >
          选择当前目录
        </Button>
      </div>

      <div className="directory-picker__selected">
        <span>已选工作目录</span>
        <code data-testid="selected-cwd" title={selectedPath ?? '尚未选择'}>
          {selectedPath ?? '尚未选择'}
        </code>
      </div>

      <div className="directory-picker__list" role="group" aria-label="目录内容" aria-busy={loading}>
        {listing?.directories.map((entry) => (
          <button key={entry.path} type="button" className="directory-picker__entry" title={entry.path} disabled={disabled} onClick={() => setPath(entry.path)}>
            {listing.currentPath === null ? <HardDrive className="directory-picker__icon" aria-hidden="true" /> : <Folder className="directory-picker__icon" aria-hidden="true" />}
            <span className="directory-picker__name">{entry.name}</span>
          </button>
        ))}
        {listing?.files.map((entry) => (
          <div key={entry.path} className="directory-picker__entry directory-picker__entry--file" title="文件不能作为工作目录" aria-disabled="true">
            <FileText className="directory-picker__icon" aria-hidden="true" />
            <span className="directory-picker__name">{entry.name}</span>
          </div>
        ))}
      </div>

      {loading && (
        <p className="directory-picker__status" role="status">
          <Spinner />
          正在读取目录…
        </p>
      )}
      {error !== null && (
        <Notice
          action={
            <Button variant="ghost" size="sm" type="button" disabled={disabled} onClick={reload}>
              <RotateCcw aria-hidden="true" />
              重试
            </Button>
          }
        >
          {error}
        </Notice>
      )}
      {!loading && error === null && empty && listing !== null && <p className="directory-picker__status">{getEmptyListingMessage(listing)}</p>}
    </div>
  )
}
