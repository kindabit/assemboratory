import { useState, type CSSProperties } from 'react'
import { AlertCircle, ChevronRight, FileText, Folder, FolderOpen } from 'lucide-react'

import { Button, Spinner } from '@/components/ui'
import { listDirectory } from '@/lib/api'
import { useAsyncResource } from '@/lib/useAsyncResource'
import { cn } from '@/lib/utils'
import type { DirectoryEntry, DirectoryListing, FileEntry } from '@/types/contract'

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
  // 折叠时保留已读到的内容；再次展开不会重复请求，目录刷新时才会重新读取。
  const { data: listing, loading, error, reload } = useAsyncResource(() => listDirectory(entry.path), entry.path + ':' + refreshVersion, {
    enabled: expanded,
    resetWhenDisabled: false,
    reloadOnEnable: false,
  })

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
        onClick={() => setExpanded((value) => !value)}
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
        {loading ? <Spinner className="files-tree-spinner" aria-label="正在读取" /> : null}
      </button>

      {expanded ? (
        <div className="files-tree-group" role="group">
          {error !== null ? (
            <TreeError depth={depth + 1} message={error} onRetry={reload} />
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
