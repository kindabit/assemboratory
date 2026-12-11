import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { AlertCircle, RotateCcw, Save } from 'lucide-react'

import { useToast } from '@/app/toast/toastContext'
import { Notice, Spinner } from '@/components/ui'
import { formatReadError, formatWriteError } from '@/features/files/errors'
import { fileNameFromPath, isContentDirty } from '@/features/files/paths'
import { readServerFile, writeServerFile } from '@/lib/api'
import { useAsyncResource } from '@/lib/useAsyncResource'
import { ConfirmSheet } from '@/mobile/components/BottomSheet'
import { FullscreenButton } from '@/mobile/components/FullscreenButton'
import { PageHeader, PathText } from '@/mobile/components/PageHeader'
import { TouchButton, TouchIconButton } from '@/mobile/components/TouchButton'
import { CodeMirrorEditor, type CodeMirrorFile, type CodeMirrorHandle } from '@/mobile/files/CodeMirrorEditor'
import { parentDirectory } from '@/mobile/files/paths'
import { filesHref, mobileHistory } from '@/mobile/router'
import { useKeyboardOpen } from '@/mobile/viewport'
import type { ServerFile } from '@/types/contract'
import '../files/editor.css'

/** 每次读取到的文件对象对应一个稳定的版本号；编辑器据此判断是否整体重置。 */
const sourceRevisions = new WeakMap<ServerFile, number>()
let revisionSequence = 0

function revisionOf(source: ServerFile): number {
  const existing = sourceRevisions.get(source)
  if (existing !== undefined) {
    return existing
  }
  revisionSequence += 1
  sourceRevisions.set(source, revisionSequence)
  return revisionSequence
}

/** 最近一次成功保存的结果；只对产生它的那次读取有效。 */
interface SavedState {
  source: ServerFile
  hash: string
  content: string
}

interface EditState {
  source: ServerFile
  dirty: boolean
}

type ConfirmIntent = 'leave' | 'reload'

export interface EditorPageProps {
  agentId: string
  path: string
}

/**
 * 单文件编辑页。
 *
 * 有未保存修改时，返回手势、顶部返回按钮和重新读取都会先弹出确认；
 * 保存失败（例如文件被外部修改）时保留编辑内容，并提示重新读取。
 */
export default function EditorPage({ agentId, path }: EditorPageProps) {
  const { notify } = useToast()
  const keyboardOpen = useKeyboardOpen()
  const editorRef = useRef<CodeMirrorHandle>(null)

  const { data: source, loading, error: readFailure, reload } = useAsyncResource(() => readServerFile(path), path)
  const [saved, setSaved] = useState<SavedState | null>(null)
  const [edit, setEdit] = useState<EditState | null>(null)
  const [saving, setSaving] = useState(false)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [readFailureDismissed, setReadFailureDismissed] = useState(false)
  const [confirm, setConfirm] = useState<ConfirmIntent | null>(null)

  const mountedRef = useRef(true)
  const savingRef = useRef(false)
  const leaveResolverRef = useRef<((allowed: boolean) => void) | null>(null)

  const savedForSource = saved?.source === source ? saved : null
  const baseline = savedForSource?.content ?? source?.content ?? ''
  const hash = savedForSource?.hash ?? source?.hash ?? ''
  const dirty = source !== null && edit?.source === source && edit.dirty
  const file = useMemo<CodeMirrorFile | null>(() => (source === null ? null : { path: source.path, content: source.content, revision: revisionOf(source) }), [source])

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      leaveResolverRef.current?.(false)
    }
  }, [])

  const handleEditorChange = useCallback(
    (value: string) => {
      if (source === null) {
        return
      }
      const next = isContentDirty(value, baseline)
      // 只有“是否有未保存修改”翻转时才更新状态，逐字输入不会重渲染页面。
      setEdit((previous) => (previous?.source === source && previous.dirty === next ? previous : { source, dirty: next }))
    },
    [source, baseline],
  )

  const save = useCallback(async () => {
    const content = editorRef.current?.getValue()
    if (savingRef.current || source === null || content === null || content === undefined) {
      return
    }
    if (!isContentDirty(content, baseline)) {
      setEdit({ source, dirty: false })
      return
    }

    savingRef.current = true
    setSaving(true)
    setSaveError(null)
    try {
      const result = await writeServerFile(source.path, content, hash)
      if (!mountedRef.current) {
        return
      }
      const latest = editorRef.current?.getValue() ?? content
      const stillDirty = isContentDirty(latest, content)
      setSaved({ source, hash: result.hash, content })
      setEdit({ source, dirty: stillDirty })
      setReadFailureDismissed(true)
      notify(stillDirty ? '已保存，之后的修改尚未保存' : '已保存')
    } catch (writeError) {
      if (!mountedRef.current) {
        return
      }
      const latest = editorRef.current?.getValue() ?? content
      setEdit({ source, dirty: isContentDirty(latest, baseline) })
      setSaveError(formatWriteError(writeError))
    } finally {
      savingRef.current = false
      if (mountedRef.current) {
        setSaving(false)
      }
    }
  }, [source, baseline, hash, notify])

  const reloadFile = useCallback(() => {
    setSaveError(null)
    setReadFailureDismissed(false)
    reload()
  }, [reload])

  // 有未保存修改时登记路由守卫；离开页面的请求会先等待用户确认。
  useEffect(() => {
    if (!dirty) {
      mobileHistory.setGuard(null)
      return
    }
    mobileHistory.setGuard(
      () =>
        new Promise<boolean>((resolve) => {
          leaveResolverRef.current = resolve
          setConfirm('leave')
        }),
    )
    return () => mobileHistory.setGuard(null)
  }, [dirty])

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

  const settleConfirm = (allowed: boolean) => {
    const intent = confirm
    const resolve = leaveResolverRef.current
    leaveResolverRef.current = null
    setConfirm(null)
    if (intent === 'leave') {
      resolve?.(allowed)
    } else if (intent === 'reload' && allowed) {
      reloadFile()
    }
  }

  const requestReload = () => {
    if (dirty) {
      setConfirm('reload')
    } else {
      reloadFile()
    }
  }

  const directory = parentDirectory(path)
  const backHref = filesHref(agentId, directory ?? undefined)
  // 重新读取失败时保留已经打开的文件，错误用横幅提示；没有任何文件时整页显示错误。
  const bannerError = saveError ?? (readFailure !== null && !readFailureDismissed ? formatReadError(readFailure) : null)

  return (
    <div className="m-page">
      <PageHeader
        title={fileNameFromPath(path)}
        subtitle={<PathText path={directory ?? path} />}
        compact={keyboardOpen}
        onBack={() => mobileHistory.back(backHref)}
        backLabel="返回文件列表"
        actions={
          <>
            <TouchIconButton label="保存" className={dirty ? 'm-icon-btn--ready' : undefined} disabled={!dirty || saving || loading} onClick={() => void save()}>
              {saving ? <Spinner aria-hidden="true" /> : <Save aria-hidden="true" />}
            </TouchIconButton>
            <TouchIconButton label="重新读取" disabled={saving || loading || source === null} onClick={requestReload}>
              <RotateCcw aria-hidden="true" />
            </TouchIconButton>
            <FullscreenButton />
          </>
        }
      />

      <div className="m-editor">
        {bannerError !== null && source !== null ? (
          <Notice
            className="m-editor__notice"
            action={
              <TouchButton variant="ghost" disabled={saving || loading} onClick={requestReload}>
                重新读取
              </TouchButton>
            }
          >
            {bannerError}
          </Notice>
        ) : null}

        <div className="m-editor__stage">
          <CodeMirrorEditor ref={editorRef} file={file} readOnly={saving} onChange={handleEditorChange} onSave={() => void save()} />
          {loading ? (
            <div className="m-editor__overlay" role="status">
              <Spinner className="size-5" />
              <span>正在读取文件…</span>
            </div>
          ) : null}
          {!loading && source === null ? (
            <div className="m-editor__overlay" role="alert">
              <AlertCircle aria-hidden="true" />
              <span>{readFailure !== null ? formatReadError(readFailure) : '无法打开这个文件。'}</span>
              <TouchButton variant="secondary" onClick={reloadFile}>
                重试
              </TouchButton>
              <TouchButton variant="ghost" onClick={() => mobileHistory.back(backHref)}>
                返回文件列表
              </TouchButton>
            </div>
          ) : null}
        </div>
      </div>

      <ConfirmSheet
        open={confirm !== null}
        onOpenChange={(open) => {
          if (!open) {
            settleConfirm(false)
          }
        }}
        title="放弃未保存的修改？"
        description={confirm === 'reload' ? '重新读取会用服务器上的内容覆盖当前文件，未保存的修改会丢失。' : '当前文件有未保存的修改，离开后这些修改会丢失。'}
        cancelLabel="继续编辑"
        confirmLabel="放弃修改"
        danger
        onConfirm={() => settleConfirm(true)}
      />
    </div>
  )
}
