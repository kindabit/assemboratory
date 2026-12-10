import '@/styles/files.css'

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import {
  AlertCircle,
  ArrowUp,
  FileText,
  Loader2,
  RefreshCw,
  Save,
} from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { ScrollArea } from '@/components/ui/scroll-area'
import { listDirectory, readServerFile, writeServerFile } from '@/lib/api'
import { cn } from '@/lib/utils'
import type { Agent, DirectoryListing } from '@/types/contract'
import {
  ConfirmDiscardDialog,
  type DiscardIntent,
} from './components/ConfirmDiscardDialog'
import { DirectoryTree } from './components/DirectoryTree'
import {
  MonacoEditor,
  type MonacoEditorHandle,
  type MonacoFile,
} from './components/MonacoEditor'
import {
  errorMessage,
  formatReadError,
  formatWriteError,
} from './errors'
import { detectLanguage } from './language'
import {
  directoryLabel,
  fileNameFromPath,
  isContentDirty,
} from './paths'

export interface FileBrowserDialogProps {
  agent: Agent
  open: boolean
  onOpenChange(open: boolean): void
}

interface OpenFile {
  path: string
  content: string
  hash: string
  language: string
  revision: number
}

/**
 * 可嵌入全局 Dialog 的服务器文件浏览器。
 *
 * `cwd` 只是首次打开的目录；通过“上级”可以继续浏览虚拟根或系统根。
 * 关闭时会卸载编辑器和所有目录节点，下次打开重新从 `cwd` 开始。
 */
export function FileBrowserDialog({
  agent,
  open,
  onOpenChange,
}: FileBrowserDialogProps) {
  if (!open) {
    return null
  }

  return (
    <FileBrowserSession
      key={agent.id}
      agent={agent}
      onClosed={() => onOpenChange(false)}
    />
  )
}

interface FileBrowserSessionProps {
  agent: Agent
  onClosed(): void
}

function FileBrowserSession({ agent, onClosed }: FileBrowserSessionProps) {
  const mountedRef = useRef(true)
  const editorRef = useRef<MonacoEditorHandle | null>(null)

  // 目录树根
  const [requestedPath, setRequestedPath] = useState<string | null>(agent.cwd)
  const [listing, setListing] = useState<DirectoryListing | null>(null)
  const [treeLoading, setTreeLoading] = useState(true)
  const [treeError, setTreeError] = useState<string | null>(null)
  const [refreshVersion, setRefreshVersion] = useState(0)
  const treeRequestRef = useRef(0)

  // 当前文件
  const [file, setFile] = useState<OpenFile | null>(null)
  const fileRef = useRef<OpenFile | null>(null)
  useEffect(() => {
    fileRef.current = file
  }, [file])
  const [selectedPath, setSelectedPath] = useState<string | null>(null)
  const [fileLoading, setFileLoading] = useState(false)
  const [fileError, setFileError] = useState<string | null>(null)
  const [dirty, setDirtyState] = useState(false)
  const dirtyRef = useRef(false)
  const baselineRef = useRef('')
  const [saving, setSaving] = useState(false)
  const savingRef = useRef(false)
  const fileRequestRef = useRef(0)
  const revisionRef = useRef(0)
  const [status, setStatus] = useState('从左侧选择要编辑的 UTF-8 文本文件')

  const [pendingIntent, setPendingIntent] = useState<DiscardIntent | null>(null)

  const updateDirty = useCallback((next: boolean) => {
    dirtyRef.current = next
    setDirtyState(next)
  }, [])

  const loadDirectory = useCallback(
    async (path: string | null): Promise<boolean> => {
      const request = treeRequestRef.current + 1
      treeRequestRef.current = request
      setRequestedPath(path)
      setTreeLoading(true)
      setTreeError(null)
      try {
        const result = await listDirectory(path)
        if (
          !mountedRef.current ||
          treeRequestRef.current !== request
        ) {
          return false
        }
        setListing(result)
        setRequestedPath(result.currentPath)
        return true
      } catch (loadError) {
        if (
          mountedRef.current &&
          treeRequestRef.current === request
        ) {
          setTreeError(errorMessage(loadError))
        }
        return false
      } finally {
        if (
          mountedRef.current &&
          treeRequestRef.current === request
        ) {
          setTreeLoading(false)
        }
      }
    },
    [],
  )

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      treeRequestRef.current += 1
      fileRequestRef.current += 1
    }
  }, [])

  useEffect(() => {
    void loadDirectory(agent.cwd)
  }, [agent.cwd, loadDirectory])

  const loadFile = useCallback(async (path: string) => {
    if (path.length === 0) {
      return
    }
    const request = fileRequestRef.current + 1
    fileRequestRef.current = request
    setSelectedPath(path)
    setFileLoading(true)
    setFileError(null)
    setStatus('正在读取文件…')

    try {
      const result = await readServerFile(path)
      if (!mountedRef.current || fileRequestRef.current !== request) {
        return
      }

      revisionRef.current += 1
      const next: OpenFile = {
        path: result.path,
        content: result.content,
        hash: result.hash,
        language: detectLanguage(result.path),
        revision: revisionRef.current,
      }
      fileRef.current = next
      baselineRef.current = result.content
      dirtyRef.current = false
      setDirtyState(false)
      setFile(next)
      setSelectedPath(result.path)
      setStatus('已读取')
      requestAnimationFrame(() => {
        if (mountedRef.current) {
          editorRef.current?.focus()
        }
      })
    } catch (readError) {
      if (!mountedRef.current || fileRequestRef.current !== request) {
        return
      }
      setFileError(formatReadError(readError))
      setStatus('读取失败')
      // 新文件读取失败时保留此前已经打开的文件，避免把编辑内容清空。
      if (fileRef.current !== null) {
        setSelectedPath(fileRef.current.path)
      }
    } finally {
      if (mountedRef.current && fileRequestRef.current === request) {
        setFileLoading(false)
      }
    }
  }, [])

  const saveFile = useCallback(async () => {
    if (savingRef.current || !dirtyRef.current) {
      return
    }
    const current = fileRef.current
    const editor = editorRef.current
    if (current === null || editor === null) {
      return
    }
    const content = editor.getValue()
    if (content === null) {
      return
    }
    if (!isContentDirty(content, baselineRef.current)) {
      updateDirty(false)
      return
    }

    savingRef.current = true
    setSaving(true)
    setFileError(null)
    setStatus('正在保存…')

    try {
      const saved = await writeServerFile(
        current.path,
        content,
        current.hash,
      )
      if (!mountedRef.current) {
        return
      }
      if (fileRef.current?.path !== current.path) {
        return
      }

      const latest = editorRef.current?.getValue() ?? content
      baselineRef.current = content
      setFile((previous) =>
        previous === null
          ? previous
          : {
              ...previous,
              content,
              hash: saved.hash,
            },
      )
      const stillDirty = isContentDirty(latest, content)
      updateDirty(stillDirty)
      setStatus(stillDirty ? '已保存，后续修改尚未保存' : '已保存')
    } catch (writeError) {
      if (!mountedRef.current) {
        return
      }
      const latest = editorRef.current?.getValue() ?? content
      updateDirty(isContentDirty(latest, baselineRef.current))
      setFileError(formatWriteError(writeError))
      setStatus('保存失败，修改尚未写入')
    } finally {
      savingRef.current = false
      if (mountedRef.current) {
        setSaving(false)
      }
    }
  }, [updateDirty])

  const requestOpenFile = useCallback(
    (path: string) => {
      if (savingRef.current) {
        setStatus('文件正在保存，请等待保存完成后再切换。')
        return
      }
      if (fileRef.current?.path === path) {
        return
      }
      if (dirtyRef.current) {
        setPendingIntent({ kind: 'open', path })
        return
      }
      void loadFile(path)
    },
    [loadFile],
  )

  const requestReload = useCallback(() => {
    if (savingRef.current) {
      setStatus('文件正在保存，请等待保存完成后再重新读取。')
      return
    }
    const target = fileRef.current?.path ?? selectedPath
    if (target === null) {
      return
    }
    if (dirtyRef.current) {
      setPendingIntent({ kind: 'reload', path: target })
      return
    }
    void loadFile(target)
  }, [loadFile, selectedPath])

  const requestClose = useCallback(() => {
    if (savingRef.current) {
      setStatus('文件正在保存，请等待保存完成后再关闭。')
      return
    }
    if (dirtyRef.current) {
      setPendingIntent({ kind: 'close' })
      return
    }
    onClosed()
  }, [onClosed])

  const confirmDiscard = useCallback(() => {
    if (pendingIntent === null) {
      return
    }
    const intent = pendingIntent
    setPendingIntent(null)
    updateDirty(false)

    if (intent.kind === 'close') {
      onClosed()
      return
    }
    void loadFile(intent.path)
  }, [loadFile, onClosed, pendingIntent, updateDirty])

  const handleEditorChange = useCallback(
    (value: string) => {
      const next = isContentDirty(value, baselineRef.current)
      if (next === dirtyRef.current) {
        return
      }
      updateDirty(next)
      setStatus(next ? '有未保存修改' : '没有未保存的修改')
    },
    [updateDirty],
  )

  useEffect(() => {
    if (pendingIntent !== null) {
      return
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) {
        return
      }
      if (event.key.toLowerCase() !== 's') {
        return
      }
      event.preventDefault()
      void saveFile()
    }
    window.addEventListener('keydown', onKeyDown, true)
    return () => window.removeEventListener('keydown', onKeyDown, true)
  }, [pendingIntent, saveFile])

  useEffect(() => {
    if (!dirty) {
      return
    }
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault()
      event.returnValue = ''
    }
    window.addEventListener('beforeunload', onBeforeUnload)
    return () => window.removeEventListener('beforeunload', onBeforeUnload)
  }, [dirty])

  const goUp = () => {
    if (listing === null || !listing.canGoUp || treeLoading) {
      return
    }
    void loadDirectory(listing.parentPath)
  }

  const refreshDirectory = async () => {
    if (treeLoading) {
      return
    }
    const refreshed = await loadDirectory(requestedPath)
    if (refreshed) {
      setRefreshVersion((value) => value + 1)
    }
  }

  const editorFile = useMemo<MonacoFile | null>(
    () =>
      file === null
        ? null
        : {
            path: file.path,
            content: file.content,
            language: file.language,
            revision: file.revision,
          },
    [file],
  )

  const displayPath = file?.path ?? selectedPath ?? ''
  const displayName = displayPath === '' ? '未选择文件' : fileNameFromPath(displayPath)
  const reloadTarget = file?.path ?? selectedPath
  const rootLabel = directoryLabel(listing?.currentPath ?? requestedPath)
  // 目录切换/刷新期间暂时禁止打开旧列表里的文件，避免误点。
  const filesDisabled = saving || treeLoading
  const discardActionLabel = useMemo(() => {
    if (pendingIntent === null) {
      return ''
    }
    switch (pendingIntent.kind) {
      case 'close':
        return '关闭对话框'
      case 'reload':
        return '重新读取文件'
      case 'open':
        return `切换到「${fileNameFromPath(pendingIntent.path)}」`
    }
  }, [pendingIntent])

  return (
    <>
      <Dialog
        open
        onOpenChange={(nextOpen) => {
          if (!nextOpen) {
            requestClose()
          }
        }}
      >
        <DialogContent className="files-dialog">
          <DialogHeader className="files-header">
            <div className="files-heading">
              <DialogTitle>服务器文件</DialogTitle>
              <DialogDescription>
                浏览与编辑 UTF-8 文本 · Ctrl / Cmd + S 保存
              </DialogDescription>
            </div>
            <Badge
              variant="outline"
              className="files-cwd-badge"
              title={agent.cwd}
            >
              {agent.cwd}
            </Badge>
          </DialogHeader>

          <div className="files-body">
            <aside className="files-tree-panel" aria-label="服务器文件树">
              <div className="files-tree-toolbar">
                <code className="files-root-path" title={rootLabel}>
                  {rootLabel}
                </code>
                <Button
                  variant="ghost"
                  size="sm"
                  className="files-up-button"
                  title="上级目录"
                  disabled={listing === null || !listing.canGoUp || treeLoading}
                  onClick={goUp}
                >
                  <ArrowUp />
                  上级
                </Button>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  title="刷新当前目录"
                  aria-label="刷新当前目录"
                  disabled={treeLoading}
                  onClick={() => void refreshDirectory()}
                >
                  <RefreshCw className={cn(treeLoading && 'files-spin')} />
                </Button>
              </div>

              {treeError !== null ? (
                <div className="files-tree-error files-tree-error-root" role="alert">
                  <AlertCircle aria-hidden="true" />
                  <span>{treeError}</span>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => void loadDirectory(requestedPath)}
                  >
                    重试
                  </Button>
                </div>
              ) : null}

              <ScrollArea className="files-tree-scroll">
                <div className="files-tree-content">
                  {treeLoading && listing === null ? (
                    <p className="files-tree-message">正在读取目录…</p>
                  ) : null}
                  {listing !== null ? (
                    <DirectoryTree
                      listing={listing}
                      selectedPath={selectedPath}
                      onOpenFile={requestOpenFile}
                      filesDisabled={filesDisabled}
                      refreshVersion={refreshVersion}
                    />
                  ) : null}
                  {!treeLoading && treeError === null && listing === null ? (
                    <p className="files-tree-message">暂无目录内容</p>
                  ) : null}
                </div>
              </ScrollArea>
            </aside>

            <section className="files-editor-panel" aria-label="文件编辑器">
              <header className="files-editor-toolbar">
                <div className="files-editor-identity">
                  <div className="files-editor-title-row">
                    <strong>{displayName}</strong>
                    {dirty ? (
                      <Badge variant="secondary" className="files-dirty-badge">
                        未保存
                      </Badge>
                    ) : null}
                  </div>
                  <code title={displayPath || undefined}>
                    {displayPath === ''
                      ? '选择左侧文件后开始编辑'
                      : displayPath}
                  </code>
                </div>
                <Button
                  size="sm"
                  className="files-save-button"
                  onClick={() => void saveFile()}
                  disabled={
                    file === null ||
                    !dirty ||
                    saving ||
                    fileLoading
                  }
                >
                  {saving ? (
                    <Loader2 className="files-spin" aria-hidden="true" />
                  ) : (
                    <Save aria-hidden="true" />
                  )}
                  {saving ? '保存中…' : '保存'}
                </Button>
              </header>

              {fileError !== null ? (
                <div className="files-editor-error" role="alert">
                  <AlertCircle aria-hidden="true" />
                  <span>{fileError}</span>
                  {reloadTarget !== null ? (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={fileLoading || saving}
                      onClick={requestReload}
                    >
                      重新读取
                    </Button>
                  ) : null}
                </div>
              ) : null}

              <div className="files-editor-stage">
                <MonacoEditor
                  ref={editorRef}
                  file={editorFile}
                  readOnly={saving}
                  onChange={handleEditorChange}
                  onSave={() => void saveFile()}
                />
                {fileLoading ? (
                  <div className="files-editor-overlay" aria-live="polite">
                    <Loader2 className="files-spinner" aria-hidden="true" />
                    <span>正在读取文件…</span>
                  </div>
                ) : null}
                {!fileLoading && file === null ? (
                  <div className="files-editor-overlay">
                    <FileText aria-hidden="true" />
                    <span>
                      {fileError === null
                        ? '从左侧选择要编辑的 UTF-8 文本文件'
                        : '读取失败，请重试或选择其他文件'}
                    </span>
                  </div>
                ) : null}
              </div>

              <footer className="files-editor-status">
                <span aria-live="polite">{status}</span>
                <span>UTF-8 · 保存时使用服务器换行</span>
              </footer>
            </section>
          </div>
        </DialogContent>
      </Dialog>

      <ConfirmDiscardDialog
        intent={pendingIntent}
        actionLabel={discardActionLabel}
        onCancel={() => setPendingIntent(null)}
        onConfirm={confirmDiscard}
      />
    </>
  )
}
