import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
} from 'react'
import {
  AlertCircle,
  ChevronRight,
  FileText,
  Folder,
  FolderOpen,
  Loader2,
} from 'lucide-react'

import { listDirectory } from '@/lib/api'
import type { DirectoryEntry, DirectoryListing, FileEntry } from '@/types/contract'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import { errorMessage } from '../errors'

interface DirectoryTreeProps {
  listing: DirectoryListing | null
  selectedPath: string | null
  onOpenFile(path: string): void
  filesDisabled?: boolean
  refreshVersion: number
}

interface DepthStyle extends CSSProperties {
  '--files-depth'?: number
}

function depthStyle(depth: number): DepthStyle {
  return { '--files-depth': depth }
}

export function DirectoryTree({
  listing,
  selectedPath,
  onOpenFile,
  filesDisabled = false,
  refreshVersion,
}: DirectoryTreeProps) {
  if (listing === null) {
    return null
  }

  return (
    <div className="files-tree" role="tree" aria-label="服务器文件树">
      {listing.directories.map((entry) => (
        <DirectoryTreeNode
          key={entry.path}
          entry={entry}
          depth={0}
          selectedPath={selectedPath}
          onOpenFile={onOpenFile}
          filesDisabled={filesDisabled}
          refreshVersion={refreshVersion}
        />
      ))}
      {listing.files.map((entry) => (
        <FileTreeNode
          key={entry.path}
          entry={entry}
          depth={0}
          selectedPath={selectedPath}
          onOpenFile={onOpenFile}
          disabled={filesDisabled}
        />
      ))}
      {listing.directories.length === 0 && listing.files.length === 0 ? (
        <p className="files-tree-message">此目录为空</p>
      ) : null}
    </div>
  )
}

interface DirectoryTreeNodeProps {
  entry: DirectoryEntry
  depth: number
  selectedPath: string | null
  onOpenFile(path: string): void
  filesDisabled: boolean
  refreshVersion: number
}

function DirectoryTreeNode({
  entry,
  depth,
  selectedPath,
  onOpenFile,
  filesDisabled,
  refreshVersion,
}: DirectoryTreeNodeProps) {
  const [expanded, setExpanded] = useState(false)
  const [listing, setListing] = useState<DirectoryListing | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const requestRef = useRef(0)
  const lastRefreshRef = useRef(refreshVersion)

  const load = useCallback(async () => {
    const request = requestRef.current + 1
    requestRef.current = request
    setLoading(true)
    setError(null)
    try {
      const result = await listDirectory(entry.path)
      if (requestRef.current !== request) {
        return
      }
      setListing(result)
    } catch (loadError) {
      if (requestRef.current !== request) {
        return
      }
      setError(errorMessage(loadError))
    } finally {
      if (requestRef.current === request) {
        setLoading(false)
      }
    }
  }, [entry.path])

  useEffect(
    () => () => {
      requestRef.current += 1
    },
    [],
  )

  useEffect(() => {
    if (lastRefreshRef.current === refreshVersion) {
      return
    }
    lastRefreshRef.current = refreshVersion
    if (expanded) {
      void load()
    }
  }, [expanded, load, refreshVersion])

  const toggle = () => {
    if (expanded) {
      setExpanded(false)
      return
    }
    setExpanded(true)
    if (listing === null && !loading) {
      void load()
    }
  }

  const empty =
    listing !== null &&
    listing.directories.length === 0 &&
    listing.files.length === 0

  return (
    <div className="files-tree-directory">
      <button
        type="button"
        role="treeitem"
        aria-expanded={expanded}
        aria-level={depth + 1}
        className="files-tree-row files-tree-directory-row"
        style={depthStyle(depth)}
        title={entry.path}
        onClick={toggle}
      >
        <ChevronRight
          className={cn(
            'files-tree-chevron',
            expanded && 'files-tree-chevron-open',
          )}
          aria-hidden="true"
        />
        {expanded ? (
          <FolderOpen className="files-tree-icon files-tree-icon-folder" aria-hidden="true" />
        ) : (
          <Folder className="files-tree-icon files-tree-icon-folder" aria-hidden="true" />
        )}
        <span className="files-tree-name">{entry.name}</span>
        {loading ? (
          <Loader2 className="files-tree-spinner" aria-label="正在读取" />
        ) : null}
      </button>

      {expanded ? (
        <div className="files-tree-group" role="group">
          {error !== null ? (
            <TreeError
              depth={depth + 1}
              message={error}
              onRetry={() => void load()}
            />
          ) : null}

          {listing !== null ? (
            <>
              {listing.directories.map((child) => (
                <DirectoryTreeNode
                  key={child.path}
                  entry={child}
                  depth={depth + 1}
                  selectedPath={selectedPath}
                  onOpenFile={onOpenFile}
                  filesDisabled={filesDisabled}
                  refreshVersion={refreshVersion}
                />
              ))}
              {listing.files.map((child) => (
                <FileTreeNode
                  key={child.path}
                  entry={child}
                  depth={depth + 1}
                  selectedPath={selectedPath}
                  onOpenFile={onOpenFile}
                  disabled={filesDisabled}
                />
              ))}
            </>
          ) : null}

          {loading && listing === null ? (
            <p
              className="files-tree-message files-tree-message-nested"
              style={depthStyle(depth + 1)}
            >
              正在读取…
            </p>
          ) : null}

          {empty && !loading && error === null ? (
            <p
              className="files-tree-message files-tree-message-nested"
              style={depthStyle(depth + 1)}
            >
              空目录
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}

interface FileTreeNodeProps {
  entry: FileEntry
  depth: number
  selectedPath: string | null
  onOpenFile(path: string): void
  disabled: boolean
}

function FileTreeNode({
  entry,
  depth,
  selectedPath,
  onOpenFile,
  disabled,
}: FileTreeNodeProps) {
  const selected = selectedPath === entry.path
  return (
    <button
      type="button"
      role="treeitem"
      aria-selected={selected}
      aria-level={depth + 1}
      className={cn('files-tree-row files-tree-file', selected && 'is-selected')}
      style={depthStyle(depth)}
      title={entry.path}
      disabled={disabled}
      onClick={() => onOpenFile(entry.path)}
    >
      <span className="files-tree-chevron-placeholder" aria-hidden="true" />
      <FileText className="files-tree-icon" aria-hidden="true" />
      <span className="files-tree-name">{entry.name}</span>
    </button>
  )
}

interface TreeErrorProps {
  depth: number
  message: string
  onRetry(): void
}

function TreeError({ depth, message, onRetry }: TreeErrorProps) {
  return (
    <div
      className="files-tree-error files-tree-error-nested"
      style={depthStyle(depth)}
      role="alert"
    >
      <AlertCircle aria-hidden="true" />
      <span>{message}</span>
      <Button variant="outline" size="sm" onClick={onRetry}>
        重试
      </Button>
    </div>
  )
}
