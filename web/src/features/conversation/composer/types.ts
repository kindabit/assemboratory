import type { Agent, PendingAttachment, Provider } from '@/features/media'
import type { EditorSettings } from '@/features/settings'

/**
 * 编辑器设置直接复用 `@/features/settings`；组件仍从本文件导入类型，
 * 便于后续统一调整而无需改动调用方。
 */
export type { EditorSettings } from '@/features/settings'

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
