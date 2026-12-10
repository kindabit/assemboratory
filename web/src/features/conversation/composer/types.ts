import type { PendingAttachment } from '@/features/media'
import type { EditorSettings } from '@/features/settings'
import type { Agent, Provider } from '@/types/contract'

export interface ComposerSubmission {
  text: string
  attachments: PendingAttachment[]
}

export interface ComposerProps {
  agent: Agent
  providers: readonly Provider[]
  settings: EditorSettings
  disabled?: boolean
  /** 由父容器执行真正的消息 API；成功后 Composer 清空草稿。 */
  onSubmit: (submission: ComposerSubmission) => Promise<void>
}
