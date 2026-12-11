import { useCallback, useState } from 'react'
import { FolderCode, MoreHorizontal } from 'lucide-react'

import { useToast } from '@/app/toast/toastContext'
import { useWorkspace } from '@/app/workspace/workspaceContext'
import { connectionLabel, Notice, StatusDot } from '@/components/ui'
import { actorStateLabel, actorStateTone } from '@/features/agents'
import type { ComposerSubmission } from '@/features/conversation/composer/types'
import { useConversationSnapshot, useConversationStore } from '@/features/conversation/store'
import { messageAgent } from '@/lib/api'
import { AgentSettingsSheet } from '@/mobile/agents/AgentSettingsSheet'
import { AsyncToolStrip } from '@/mobile/chat/AsyncToolStrip'
import { MobileComposer } from '@/mobile/chat/Composer'
import { InteractionCards } from '@/mobile/chat/InteractionCards'
import { MessageList } from '@/mobile/chat/MessageList'
import { FullscreenButton } from '@/mobile/components/FullscreenButton'
import { MissingPage } from '@/mobile/components/MissingPage'
import { PageHeader } from '@/mobile/components/PageHeader'
import { PageLoading } from '@/mobile/components/PageState'
import { TouchIconButton } from '@/mobile/components/TouchButton'
import { agentsHref, filesHref, mobileHistory, useMobileNavigate } from '@/mobile/router'
import { useKeyboardOpen } from '@/mobile/viewport'
import type { Agent } from '@/types/contract'
import '../chat/chat.css'

export default function ChatPage({ agentId }: { agentId: string }) {
  const { agents, initialized } = useWorkspace()
  const agent = agents.find((item) => item.id === agentId)

  if (!initialized) {
    return (
      <div className="m-page">
        <PageLoading label="正在连接 Agent…" />
      </div>
    )
  }
  if (agent === undefined) {
    return <MissingPage title="找不到这个 Agent" description="它可能已被删除。" onBack={() => mobileHistory.back(agentsHref())} backLabel="返回 Agent 列表" />
  }
  // 切换到另一个 Agent 时重新开始，输入框草稿不带过去。
  return <ChatSession key={agent.id} agent={agent} />
}

/**
 * 与单个 Agent 的对话。
 *
 * 会话 store 只在本页挂载期间保持连接：离开页面后订阅随即关闭，
 * 不在后台持续占用电量与流量。
 */
function ChatSession({ agent }: { agent: Agent }) {
  const { workspace, providers } = useWorkspace()
  const { notify } = useToast()
  const navigate = useMobileNavigate()
  const keyboardOpen = useKeyboardOpen()
  const [settingsOpen, setSettingsOpen] = useState(false)

  const store = workspace.ensureConversation(agent.id)
  useConversationStore(store)
  const state = useConversationSnapshot(store)

  const reportError = useCallback((message: string) => notify(message, true), [notify])

  const submit = useCallback(
    async ({ text, attachments }: ComposerSubmission) => {
      await messageAgent(
        agent.id,
        text,
        attachments.map((attachment) => ({
          media: attachment.media,
          mediaName: attachment.file.name,
          preview: attachment.preview ?? undefined,
          previewName: attachment.preview ? 'preview.webp' : undefined,
        })),
      )
    },
    [agent.id],
  )

  const subtitle =
    state.connection === 'connected'
      ? `${actorStateLabel(agent.actorState)} · ${agent.modelId}`
      : `${connectionLabel(state.connection)} · ${actorStateLabel(agent.actorState)}`

  return (
    <div className="m-page">
      <PageHeader
        title={agent.name}
        status={<StatusDot tone={actorStateTone(agent.actorState)} />}
        subtitle={subtitle}
        compact={keyboardOpen}
        onBack={() => mobileHistory.back(agentsHref())}
        backLabel="返回 Agent 列表"
        actions={
          <>
            <span className="m-hide-compact">
              <FullscreenButton />
            </span>
            <TouchIconButton label="浏览文件" onClick={() => navigate(filesHref(agent.id))}>
              <FolderCode aria-hidden="true" />
            </TouchIconButton>
            <TouchIconButton label="Agent 设置" onClick={() => setSettingsOpen(true)}>
              <MoreHorizontal aria-hidden="true" />
            </TouchIconButton>
          </>
        }
      />

      {agent.error ? (
        <Notice className="m-chat__notice">
          <strong>Agent 错误</strong>
          <span>{agent.error}</span>
        </Notice>
      ) : null}

      <MessageList store={store} state={state} onError={reportError} />
      <InteractionCards agentId={agent.id} interactions={state.interactions} onError={reportError} />
      <AsyncToolStrip agentId={agent.id} calls={state.asyncToolCalls} onError={reportError} />
      <MobileComposer agent={agent} providers={providers} disabled={agent.archived} onSubmit={submit} />

      <AgentSettingsSheet agent={settingsOpen ? agent : null} onClose={() => setSettingsOpen(false)} />
    </div>
  )
}
