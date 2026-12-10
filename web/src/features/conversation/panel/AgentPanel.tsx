import { memo, useCallback } from 'react'
import { FolderCode, X } from 'lucide-react'

import { useToast } from '@/app/toast/toastContext'
import { useWorkspace } from '@/app/workspace/workspaceContext'
import { Badge, connectionLabel, connectionTone, IconButton, Notice, StatusDot, Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui'
import { actorStateLabel, actorStateTone, AgentCommandButtons, AsyncToolList } from '@/features/agents'
import { messageAgent } from '@/lib/api'
import type { Agent, Provider } from '@/types/contract'
import type { EditorSettings } from '@/features/settings'
import { Composer, type ComposerSubmission } from '../composer'
import { InteractionList } from '../interactions/InteractionList'
import { useConversationSnapshot } from '../store'
import { MessageList } from './MessageList'
import './panel.css'

const MemoComposer = memo(Composer)

export interface AgentPanelProps {
  agent: Agent
  providers: readonly Provider[]
  settings: EditorSettings
  onOpenFiles(agent: Agent): void
}

/** 单个 Agent 的分屏：状态与运行控制、对话、工具交互与输入框。 */
export function AgentPanel({ agent, providers, settings, onOpenFiles }: AgentPanelProps) {
  const { workspace } = useWorkspace()
  const { notify } = useToast()
  const store = workspace.ensureConversation(agent.id)
  const conversation = useConversationSnapshot(store)

  const onSubmit = useCallback(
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
  const reportError = useCallback((message: string) => notify(message, true), [notify])

  const tps = conversation.tps ?? (agent.latestTps > 0 ? agent.latestTps : null)
  const cacheRate = agent.latestCacheHitRate > 0 ? `${Math.round(agent.latestCacheHitRate * 100)}%` : null
  const { connection, connectionError } = conversation

  return (
    <section className="agent-panel" aria-label={`${agent.name} 的对话`}>
      <header className="panel-header">
        <div className="panel-title-block">
          <div className="panel-title-row">
            <StatusDot tone={actorStateTone(agent.actorState)} />
            <h2>{agent.name}</h2>
            {agent.autoMode ? <Badge variant="secondary">自动</Badge> : null}
            {agent.archived ? <Badge variant="outline">已归档</Badge> : null}
          </div>
          <div className="panel-meta-row">
            <span>{actorStateLabel(agent.actorState)}</span>
            <span className="panel-model">{agent.modelId}</span>
            <div className="panel-cwd">
              <Tooltip>
                <TooltipTrigger render={<button type="button" aria-label={`浏览 ${agent.cwd}`} onClick={() => onOpenFiles(agent)} />}>
                  <FolderCode aria-hidden="true" />
                  <span>{agent.cwd}</span>
                </TooltipTrigger>
                <TooltipContent side="bottom">浏览 {agent.cwd}</TooltipContent>
              </Tooltip>
            </div>
          </div>
        </div>
        <div className="panel-header-actions">
          {tps !== null || cacheRate ? (
            <div className="panel-inference-stats">
              {tps !== null ? (
                <span>
                  <strong>{tps.toFixed(1)}</strong> tok/s
                </span>
              ) : null}
              {cacheRate ? <span>缓存 {cacheRate}</span> : null}
            </div>
          ) : null}
          <span className="panel-connection" title={connectionError ?? connectionLabel(connection)}>
            <StatusDot tone={connectionTone(connection)} pulse={connection === 'connecting' || connection === 'reconnecting'} />
          </span>
          <AgentCommandButtons agent={agent} onError={reportError} />
          <IconButton label="关闭分屏" onClick={() => workspace.closeAgent(agent.id)}>
            <X />
          </IconButton>
        </div>
      </header>
      {agent.error ? (
        <Notice className="agent-error">
          <strong>Agent 错误</strong>
          <span>{agent.error}</span>
        </Notice>
      ) : null}
      <AsyncToolList agentId={agent.id} calls={conversation.asyncToolCalls} onError={reportError} />
      <InteractionList agentId={agent.id} interactions={conversation.interactions} onError={reportError} />
      <MessageList store={store} state={conversation} onError={reportError} />
      <div className="composer-wrap">
        <MemoComposer agent={agent} providers={providers} settings={settings} disabled={agent.archived} onSubmit={onSubmit} />
      </div>
    </section>
  )
}
