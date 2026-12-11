import { useLayoutEffect, useMemo, useRef, useState, type ChangeEvent, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import { AlertCircle, ArrowUp, File as FileIcon, Image as ImageIcon, Music, Paperclip, Video, X } from 'lucide-react'

import { Spinner } from '@/components/ui'
import type { ComposerSubmission } from '@/features/conversation/composer/types'
import { acceptedMimeTypes, attachmentCapabilityLabel, formatBytes, mediaKind, usePendingAttachments, type PendingAttachment } from '@/features/media'
import { isImeComposing } from '@/features/settings'
import { errorMessage } from '@/lib/errors'
import { TouchIconButton } from '@/mobile/components/TouchButton'
import type { Agent, Provider } from '@/types/contract'

export interface MobileComposerProps {
  agent: Agent
  providers: readonly Provider[]
  disabled?: boolean
  /** 由页面执行真正的消息 API；成功后清空草稿。 */
  onSubmit(submission: ComposerSubmission): Promise<void>
}

function AttachmentIcon({ file }: { file: File }) {
  const kind = mediaKind(file.type)
  if (kind === 'image') return <ImageIcon aria-hidden="true" />
  if (kind === 'video') return <Video aria-hidden="true" />
  if (kind === 'audio') return <Music aria-hidden="true" />
  return <FileIcon aria-hidden="true" />
}

function AttachmentChip({ attachment, disabled, onRemove }: { attachment: PendingAttachment; disabled: boolean; onRemove(id: string): void }) {
  const name = attachment.file.name || '未命名附件'
  return (
    <li className="m-composer__chip">
      <span className="m-composer__thumb">
        {attachment.previewUrl ? <img src={attachment.previewUrl} alt={`${name} 缩略图`} /> : <AttachmentIcon file={attachment.file} />}
      </span>
      <span className="m-composer__chip-copy">
        <span>{name}</span>
        <small>
          {formatBytes(attachment.file.size)}
          {attachment.status === 'preparing' ? ' · 预览生成中' : ''}
        </small>
      </span>
      <TouchIconButton label={`移除附件 ${name}`} disabled={disabled} onClick={() => onRemove(attachment.id)}>
        <X aria-hidden="true" />
      </TouchIconButton>
    </li>
  )
}

/**
 * 消息输入框。
 *
 * 输入框随内容长高，高度上限跟随可见视口收缩；软键盘的 Enter 只换行，
 * 发送靠右侧按钮（外接键盘可用 Ctrl / ⌘ + Enter）。
 */
export function MobileComposer({ agent, providers, disabled = false, onSubmit }: MobileComposerProps) {
  const accepted = useMemo(() => acceptedMimeTypes(providers, agent), [agent, providers])
  const capability = useMemo(() => attachmentCapabilityLabel(providers, agent), [agent, providers])

  const [text, setText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [sending, setSending] = useState(false)

  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const composingRef = useRef(false)
  const submittingRef = useRef(false)

  const { attachments, isPreparing, addFiles, removeAttachment, clearAttachments, validateForSubmit } = usePendingAttachments({
    agent,
    providers,
    disabled: disabled || sending,
  })

  const busy = disabled || sending
  const canAttach = !busy && accepted.length > 0
  const canSend = !busy && !isPreparing && text.trim().length > 0

  useLayoutEffect(() => {
    const node = textareaRef.current
    if (!node) return
    node.style.height = 'auto'
    node.style.height = `${node.scrollHeight}px`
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
    if (composingRef.current || isImeComposing({ isComposing: event.nativeEvent.isComposing, keyCode: event.nativeEvent.keyCode, nativeEvent: event.nativeEvent })) {
      return
    }
    if (event.key !== 'Enter' || !(event.ctrlKey || event.metaKey)) {
      return
    }
    event.preventDefault()
    if (canSend) {
      void submit()
    } else if (isPreparing) {
      setError('图片 WebP 预览仍在生成，请稍候')
    }
  }

  const handleFileChange = (event: ChangeEvent<HTMLInputElement>) => {
    handleFiles(Array.from(event.currentTarget.files ?? []))
    event.currentTarget.value = ''
  }

  async function submit() {
    if (submittingRef.current || !canSend) return
    const validationError = validateForSubmit()
    if (validationError) {
      setError(validationError)
      return
    }

    submittingRef.current = true
    setSending(true)
    setError(null)
    try {
      await onSubmit({ text, attachments: [...attachments] })
      setText('')
      clearAttachments()
    } catch (submitError) {
      setError(errorMessage(submitError, '消息发送失败，请重试'))
    } finally {
      submittingRef.current = false
      setSending(false)
    }
  }

  const placeholder = disabled ? '当前 Agent 不可发送消息' : sending ? '正在发送…' : '输入消息…'

  return (
    <div className="m-composer">
      {attachments.length > 0 ? (
        <ul className="m-composer__attachments" aria-label="待发送附件">
          {attachments.map((attachment) => (
            <AttachmentChip key={attachment.id} attachment={attachment} disabled={busy} onRemove={removeAttachment} />
          ))}
        </ul>
      ) : null}

      {error ? (
        <p className="m-composer__error" role="alert">
          <AlertCircle aria-hidden="true" />
          {error}
        </p>
      ) : null}

      <div className="m-composer__row">
        <textarea
          ref={textareaRef}
          className="m-composer__input"
          rows={1}
          value={text}
          disabled={busy}
          placeholder={placeholder}
          aria-label="消息内容"
          enterKeyHint="enter"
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
        <TouchIconButton label="添加附件" title={capability} disabled={!canAttach} onClick={() => fileInputRef.current?.click()}>
          <Paperclip aria-hidden="true" />
        </TouchIconButton>
        <input ref={fileInputRef} className="m-composer__file" type="file" multiple accept={accepted || undefined} disabled={!canAttach} onChange={handleFileChange} tabIndex={-1} />
        <button type="button" className="m-composer__send" disabled={!canSend} aria-label="发送消息" onClick={() => void submit()}>
          {sending ? <Spinner aria-hidden="true" /> : <ArrowUp aria-hidden="true" />}
        </button>
      </div>
    </div>
  )
}
