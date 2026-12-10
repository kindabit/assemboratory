import { useCallback, useEffect, useRef, useState } from 'react'
import { ChevronUp, FileText, Folder, HardDrive, Loader2, RotateCcw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { listDirectory } from '@/lib/api'
import type { DirectoryListing } from '@/types/contract'
import {
  canSelectLocation,
  formatDirectoryError,
  getEmptyListingMessage,
  getLocationLabel,
  getParentTarget,
  isListingEmpty,
} from './directory'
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
 * 请求带代次校验，快速切换目录时旧响应不会覆盖新目录。
 */
export function DirectoryPicker({ selectedPath, onSelect, disabled = false }: DirectoryPickerProps) {
  const [listing, setListing] = useState<DirectoryListing | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const generation = useRef(0)
  const requestedPath = useRef<string | null>(null)
  const mounted = useRef(true)

  const load = useCallback(async (path: string | null) => {
    const requestGeneration = generation.current + 1
    generation.current = requestGeneration
    requestedPath.current = path
    setLoading(true)
    setError(null)
    try {
      const response = await listDirectory(path)
      if (!mounted.current || generation.current !== requestGeneration) return
      setListing(response)
      setLoading(false)
    } catch (cause) {
      if (!mounted.current || generation.current !== requestGeneration) return
      setError(formatDirectoryError(cause))
      setLoading(false)
    }
  }, [])

  // 始终从虚拟根开始：Windows 显示盘符，其他平台从 `/` 开始。
  useEffect(() => {
    mounted.current = true
    void load(null)
    return () => {
      mounted.current = false
      // 让卸载期间返回的响应直接作废。
      generation.current += 1
    }
  }, [load])

  const parent = getParentTarget(listing)
  const selectable = canSelectLocation(listing)
  const empty = isListingEmpty(listing)
  const location = getLocationLabel(listing)

  return (
    <div className="directory-picker">
      <div className="directory-picker__toolbar">
        <code className="directory-picker__location" title={location}>
          {location}
        </code>
        <Button
          variant="outline"
          size="sm"
          type="button"
          onClick={() => void load(parent.path)}
          disabled={disabled || loading || !parent.canGoUp}
        >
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
          <button
            key={entry.path}
            type="button"
            className="directory-picker__entry directory-picker__entry--directory"
            title={entry.path}
            disabled={disabled}
            onClick={() => void load(entry.path)}
          >
            {listing.currentPath === null ? (
              <HardDrive className="directory-picker__icon" aria-hidden="true" />
            ) : (
              <Folder className="directory-picker__icon" aria-hidden="true" />
            )}
            <span className="directory-picker__name">{entry.name}</span>
          </button>
        ))}
        {listing?.files.map((entry) => (
          <div
            key={entry.path}
            className="directory-picker__entry directory-picker__entry--file"
            title="文件不能作为工作目录"
            aria-disabled="true"
          >
            <FileText className="directory-picker__icon" aria-hidden="true" />
            <span className="directory-picker__name">{entry.name}</span>
          </div>
        ))}
      </div>

      {loading && (
        <p className="directory-picker__status" role="status">
          <Loader2 className="directory-picker__icon directory-picker__icon--spin" aria-hidden="true" />
          正在读取目录…
        </p>
      )}
      {error !== null && (
        <div className="directory-picker__error" role="alert">
          <span>{error}</span>
          <Button
            variant="ghost"
            size="sm"
            type="button"
            disabled={disabled}
            onClick={() => void load(requestedPath.current)}
          >
            <RotateCcw aria-hidden="true" />
            重试
          </Button>
        </div>
      )}
      {!loading && error === null && empty && listing !== null && (
        <p className="directory-picker__status">{getEmptyListingMessage(listing)}</p>
      )}
    </div>
  )
}
