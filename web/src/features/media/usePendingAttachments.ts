import { useCallback, useEffect, useRef, useState } from 'react'
import { validateAttachment, shouldGeneratePreview } from './modality'
import { createBlobUrl, revokeBlobUrl } from './objectUrl'
import { generateWebPPreview } from './preview'
import type { Agent, PendingAttachment, Provider } from './types'

let attachmentSequence = 0

function nextAttachmentId(file: File): string {
  attachmentSequence += 1
  return `${file.name}-${file.lastModified}-${attachmentSequence}`
}

function toErrorMessage(error: unknown): string {
  if (error instanceof Error && error.message) return error.message
  if (typeof error === 'string' && error) return error
  return '未知错误'
}

export interface AddFilesResult {
  added: number
  errors: string[]
}

export interface UsePendingAttachmentsOptions {
  agent: Agent
  providers: readonly Provider[]
  disabled?: boolean
}

export interface PendingAttachmentsController {
  attachments: PendingAttachment[]
  /** 是否有图片正在生成 WebP 预览；为 true 时不应发送。 */
  isPreparing: boolean
  addFiles: (files: FileList | readonly File[]) => AddFilesResult
  removeAttachment: (id: string) => void
  clearAttachments: () => void
  /** 发送前再次校验附件与当前模型能力。返回错误或 null。 */
  validateForSubmit: () => string | null
}

/**
 * 管理待发送附件及其 Object URL 生命周期。
 *
 * 该 hook 不依赖任何消息 API，父容器负责真正的上传。组件卸载、移除附件或发送
 * 成功后都会 revoke 预览 Object URL。
 */
export function usePendingAttachments({
  agent,
  providers,
  disabled = false,
}: UsePendingAttachmentsOptions): PendingAttachmentsController {
  const [attachments, setAttachments] = useState<PendingAttachment[]>([])
  const attachmentsRef = useRef<PendingAttachment[]>([])
  const mountedRef = useRef(true)

  const commit = useCallback((next: PendingAttachment[]) => {
    attachmentsRef.current = next
    setAttachments(next)
  }, [])

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      for (const attachment of attachmentsRef.current) {
        revokeBlobUrl(attachment.previewUrl)
      }
    }
  }, [])

  const addFiles = useCallback(
    (input: FileList | readonly File[]): AddFilesResult => {
      const result: AddFilesResult = { added: 0, errors: [] }
      if (disabled) {
        result.errors.push('当前不可添加附件')
        return result
      }

      const current = attachmentsRef.current
      const next = [...current]
      const previewJobs: PendingAttachment[] = []

      for (const file of Array.from(input)) {
        const error = validateAttachment(providers, agent, file)
        if (error) {
          result.errors.push(error)
          continue
        }

        const needsPreview = shouldGeneratePreview(file)
        const attachment: PendingAttachment = {
          id: nextAttachmentId(file),
          file,
          media: file,
          preview: null,
          previewUrl: needsPreview ? createBlobUrl(file, file.type) : null,
          status: needsPreview ? 'preparing' : 'ready',
        }
        next.push(attachment)
        result.added += 1
        if (needsPreview) previewJobs.push(attachment)
      }

      if (result.added > 0) commit(next)

      for (const attachment of previewJobs) {
        void generateWebPPreview(attachment.file)
          .then(({ blob }) => {
            if (!mountedRef.current) return
            const latest = attachmentsRef.current
            const index = latest.findIndex((item) => item.id === attachment.id)
            if (index < 0) return
            const updated = [...latest]
            updated[index] = {
              ...updated[index],
              preview: blob,
              status: 'ready',
              error: undefined,
            }
            commit(updated)
          })
          .catch((error: unknown) => {
            if (!mountedRef.current) return
            const latest = attachmentsRef.current
            const index = latest.findIndex((item) => item.id === attachment.id)
            if (index < 0) return
            const updated = [...latest]
            updated[index] = {
              ...updated[index],
              status: 'ready',
              error: `无法生成 WebP 预览，将只上传原文件：${toErrorMessage(error)}`,
            }
            commit(updated)
          })
      }

      return result
    },
    [agent, commit, disabled, providers],
  )

  const removeAttachment = useCallback(
    (id: string) => {
      const current = attachmentsRef.current
      const target = current.find((attachment) => attachment.id === id)
      revokeBlobUrl(target?.previewUrl)
      commit(current.filter((attachment) => attachment.id !== id))
    },
    [commit],
  )

  const clearAttachments = useCallback(() => {
    for (const attachment of attachmentsRef.current) {
      revokeBlobUrl(attachment.previewUrl)
    }
    commit([])
  }, [commit])

  const validateForSubmit = useCallback((): string | null => {
    for (const attachment of attachmentsRef.current) {
      const error = validateAttachment(providers, agent, attachment.file)
      if (error) return error
    }
    return null
  }, [agent, providers])

  return {
    attachments,
    isPreparing: attachments.some((attachment) => attachment.status === 'preparing'),
    addFiles,
    removeAttachment,
    clearAttachments,
    validateForSubmit,
  }
}
