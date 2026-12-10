import {
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type ClipboardEvent as ReactClipboardEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react'
import {
  AlertCircle,
  File as FileIcon,
  Image as ImageIcon,
  Loader2,
  Music,
  Paperclip,
  Send,
  Video,
  X,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from '@/components/ui/tooltip'
import { cn } from '@/lib/utils'
import {
  editorSendIntent,
  isImeComposing,
  normalizeEditorSettings,
} from '@/features/settings'
import {
  acceptedMimeTypes,
  attachmentCapabilityLabel,
  createBlobUrl,
  formatBytes,
  mediaKind,
  MediaPreviewDialog,
  usePendingAttachments,
  type AttachmentPreviewDescriptor,
  type PendingAttachment,
} from '@/features/media'
import type { ComposerProps, ComposerSubmission } from './types'
import { sendHint, tabHint } from './hints'
import './composer.css'

function errorMessage(error: unknown): string {
  if (error instanceof Error && error.message) return error.message
  if (typeof error === 'string' && error) return error
  return '消息发送失败，请重试'
}

function AttachmentIcon({ file }: { file: File }) {
  const kind = mediaKind(file.type)
  if (kind === 'image') return <ImageIcon aria-hidden="true" />
  if (kind === 'video') return <Video aria-hidden="true" />
  if (kind === 'audio') return <Music aria-hidden="true" />
  return <FileIcon aria-hidden="true" />
}

function AttachmentChip({
  attachment,
  disabled,
  onPreview,
  onRemove,
}: {
  attachment: PendingAttachment
  disabled: boolean
  onPreview: (attachment: PendingAttachment) => void
  onRemove: (id: string) => void
}) {
  const name = attachment.file.name || '未命名附件'
  const preparing = attachment.status === 'preparing'

  return (
    <li
      className={cn('composer-attachment', preparing && 'is-preparing')}
      data-testid="composer-attachment"
    >
      <button
        type="button"
        className="composer-attachment-preview"
        onClick={() => onPreview(attachment)}
        title={`预览 ${name}`}
      >
        <span className="composer-attachment-thumb">
          {attachment.previewUrl ? (
            <img src={attachment.previewUrl} alt={`${name} 缩略图`} />
          ) : (
            <AttachmentIcon file={attachment.file} />
          )}
        </span>
        <span className="composer-attachment-copy">
          <span title={name}>{name}</span>
          <small>
            {formatBytes(attachment.file.size)}
            {preparing ? ' · 预览生成中' : ''}
          </small>
        </span>
      </button>
      {attachment.error && (
        <span
          className="composer-attachment-warning"
          title={attachment.error}
          aria-label={attachment.error}
        >
          <AlertCircle aria-hidden="true" />
        </span>
      )}
      {preparing && (
        <Loader2
          className="composer-spinner"
          aria-label="正在生成预览"
        />
      )}
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        className="composer-attachment-remove"
        onClick={() => onRemove(attachment.id)}
        disabled={disabled}
        aria-label={`移除附件 ${name}`}
      >
        <X aria-hidden="true" />
      </Button>
    </li>
  )
}

/**
 * 受控消息编辑器。
 *
 * 文本和待发送附件由组件内部维护；真正的消息 API 由 `onSubmit` 交给父容器。
 * 发送成功后清空草稿和附件，失败时保留草稿并显示错误。
 */
export function Composer({
  agent,
  providers,
  settings,
  disabled = false,
  onSubmit,
}: ComposerProps) {
  const normalizedSettings = useMemo(
    () => normalizeEditorSettings(settings),
    [settings],
  )
  const accepted = useMemo(
    () => acceptedMimeTypes(providers, agent),
    [agent, providers],
  )
  const capability = useMemo(
    () => attachmentCapabilityLabel(providers, agent),
    [agent, providers],
  )

  const [text, setText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [sending, setSending] = useState(false)
  const [preview, setPreview] = useState<AttachmentPreviewDescriptor | null>(null)

  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const caretRef = useRef<number | null>(null)
  const composingRef = useRef(false)
  const submittingRef = useRef(false)

  const {
    attachments,
    isPreparing,
    addFiles,
    removeAttachment,
    clearAttachments,
    validateForSubmit,
  } = usePendingAttachments({
    agent,
    providers,
    disabled: disabled || sending,
  })

  const busy = disabled || sending
  const canAttach = !busy && accepted.length > 0
  const canSend = !busy && !isPreparing && text.trim().length > 0
  const attachmentWarnings = attachments
    .map((attachment) => attachment.error)
    .filter((warning): warning is string => Boolean(warning))

  useLayoutEffect(() => {
    const caret = caretRef.current
    const textarea = textareaRef.current
    if (caret === null || !textarea) return
    textarea.focus()
    textarea.setSelectionRange(caret, caret)
    caretRef.current = null
  }, [text])

  const handleFiles = (files: readonly File[]) => {
    if (files.length === 0 || busy) return
    const result = addFiles(files)
    if (result.errors.length > 0) {
      setError(result.errors.join('；'))
    } else if (result.added > 0) {
      setError(null)
    }
  }

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    // React 合成事件不直接暴露 isComposing，把它和原生事件一起交给共享 helper。
    const keyEvent = {
      key: event.key,
      shiftKey: event.shiftKey,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      isComposing: event.nativeEvent.isComposing,
      keyCode: event.keyCode,
      nativeEvent: event.nativeEvent,
    }
    if (composingRef.current || isImeComposing(keyEvent)) {
      return
    }

    if (event.key === 'Tab') {
      event.preventDefault()
      const target = event.currentTarget
      const start = target.selectionStart ?? text.length
      const end = target.selectionEnd ?? start
      const insertion =
        normalizedSettings.tabMode === 'tab'
          ? '\t'
          : ' '.repeat(normalizedSettings.spaceCount)
      setText((current) => `${current.slice(0, start)}${insertion}${current.slice(end)}`)
      caretRef.current = start + insertion.length
      return
    }

    if (editorSendIntent(keyEvent, normalizedSettings) !== 'send') return

    if (canSend) {
      event.preventDefault()
      void submit()
    } else if (isPreparing) {
      event.preventDefault()
      setError('图片 WebP 预览仍在生成，请稍候')
    }
  }

  const handlePaste = (event: ReactClipboardEvent<HTMLDivElement>) => {
    const files = Array.from(event.clipboardData.files)
    if (files.length === 0) return
    if (busy) {
      event.preventDefault()
      return
    }
    const hasText = event.clipboardData.getData('text/plain').length > 0
    if (!hasText) event.preventDefault()
    handleFiles(files)
  }

  const handleFileChange = (event: ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(event.currentTarget.files ?? [])
    handleFiles(files)
    event.currentTarget.value = ''
  }

  const openAttachmentPreview = (attachment: PendingAttachment) => {
    const url = createBlobUrl(attachment.file, attachment.file.type)
    if (!url) {
      setError('当前环境无法创建附件预览')
      return
    }
    setPreview({
      name: attachment.file.name || '未命名附件',
      mime: attachment.file.type || 'application/octet-stream',
      size: attachment.file.size,
      url,
      revokeOnClose: true,
    })
  }

  async function submit() {
    if (submittingRef.current) return
    if (disabled || sending || isPreparing) return
    if (text.trim().length === 0) return

    const validationError = validateForSubmit()
    if (validationError) {
      setError(validationError)
      return
    }

    const submission: ComposerSubmission = {
      text,
      attachments: [...attachments],
    }

    submittingRef.current = true
    setSending(true)
    setError(null)
    try {
      await onSubmit(submission)
      setText('')
      clearAttachments()
      textareaRef.current?.focus()
    } catch (submitError) {
      setError(errorMessage(submitError))
    } finally {
      submittingRef.current = false
      setSending(false)
    }
  }

  const placeholder = disabled
    ? '当前 Agent 不可发送消息'
    : sending
      ? '正在发送…'
      : '输入消息；可粘贴文本或媒体附件…'

  return (
    <div className="composer-root" data-testid="composer" onPaste={handlePaste}>
      {attachments.length > 0 && (
        <ul className="composer-attachments" aria-label="待发送附件">
          {attachments.map((attachment) => (
            <AttachmentChip
              key={attachment.id}
              attachment={attachment}
              disabled={busy}
              onPreview={openAttachmentPreview}
              onRemove={removeAttachment}
            />
          ))}
        </ul>
      )}

      <div className="composer-input-row">
        <textarea
          ref={textareaRef}
          className="composer-textarea"
          rows={3}
          value={text}
          disabled={busy}
          placeholder={placeholder}
          aria-label="消息内容"
          data-testid="composer-textarea"
          onChange={(event) => {
            setText(event.currentTarget.value)
            if (error) setError(null)
          }}
          onKeyDown={handleKeyDown}
          onCompositionStart={() => {
            composingRef.current = true
          }}
          onCompositionEnd={() => {
            composingRef.current = false
          }}
        />

        <div className="composer-actions">
          <TooltipProvider delay={200}>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="composer-action"
                    onClick={() => fileInputRef.current?.click()}
                    disabled={!canAttach}
                    aria-label="添加附件"
                    data-testid="composer-attach"
                  />
                }
              >
                <Paperclip aria-hidden="true" />
              </TooltipTrigger>
              <TooltipContent side="top">{capability}</TooltipContent>
            </Tooltip>
          </TooltipProvider>
          <input
            ref={fileInputRef}
            className="composer-file-input"
            type="file"
            multiple
            accept={accepted || undefined}
            disabled={!canAttach}
            onChange={handleFileChange}
            tabIndex={-1}
            data-testid="composer-file-input"
          />
          <Button
            type="button"
            size="icon"
            className="composer-action composer-send"
            onClick={() => void submit()}
            disabled={!canSend}
            aria-label="发送消息"
            data-testid="composer-send"
          >
            {sending ? (
              <Loader2 className="composer-spinner" aria-hidden="true" />
            ) : (
              <Send aria-hidden="true" />
            )}
          </Button>
        </div>
      </div>

      <div className="composer-meta">
        <span>{sendHint(normalizedSettings)}</span>
        <span>{tabHint(normalizedSettings)}</span>
      </div>

      {isPreparing && (
        <p className="composer-status" role="status" data-testid="composer-preparing">
          <Loader2 className="composer-spinner" aria-hidden="true" />
          正在生成图片 WebP 预览，完成后即可发送…
        </p>
      )}

      {attachmentWarnings.map((warning, index) => (
        <p className="composer-warning" role="status" key={`${index}-${warning}`}>
          <AlertCircle aria-hidden="true" />
          {warning}
        </p>
      ))}

      {error && (
        <p className="composer-error" role="alert" data-testid="composer-error">
          <AlertCircle aria-hidden="true" />
          {error}
        </p>
      )}

      <MediaPreviewDialog preview={preview} onClose={() => setPreview(null)} />
    </div>
  )
}
