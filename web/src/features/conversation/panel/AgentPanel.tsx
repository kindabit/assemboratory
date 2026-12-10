import { memo, useCallback } from 'react'
import { FolderCode, HeartPulse, X } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { useWorkspace } from '@/app/workspace/WorkspaceProvider'
import { messageAgent } from '@/lib/api'
import { cn } from '@/lib/utils'
import { hasChildAgents } from '../model'
import { useConversationSnapshot } from '../store'
import { Composer, type ComposerSubmission, type EditorSettings } from '../composer'
import { InteractionList } from '../interactions/InteractionList'
import { AgentActions, AgentCommandButtons } from '@/features/agents/lifecycle/AgentActions'
import { AsyncToolList } from '@/features/agents/lifecycle/AsyncToolList'
import { MessageList } from './MessageList'
import type { Agent, Provider } from '@/types/contract'
import './panel.css'

const MemoComposer = memo(Composer)

interface AgentPanelProps {
  agent: Agent
  providers: readonly Provider[]
  settings: EditorSettings
  onOpenFiles(agent: Agent): void
  onConfigure(agent: Agent): void
  onCacheHeartbeat(agent: Agent): void
}

const actorLabels = { NoActor: '待命', Running: '运行中', Pausing: '正在暂停', Paused: '已暂停', Stopping: '正在停止', Stopped: '已停止' }

export function AgentPanel({ agent, providers, settings, onOpenFiles, onConfigure, onCacheHeartbeat }: AgentPanelProps) {
  const { agents, closeAgent, upsertAgent, getConversation, notify } = useWorkspace()
  const store = getConversation(agent.id)
  const conversation = useConversationSnapshot(store)
  const onSubmit = useCallback(async ({ text, attachments }: ComposerSubmission) => {
    await messageAgent(agent.id, text, attachments.map((attachment) => ({
      media: attachment.media,
      mediaName: attachment.file.name,
      preview: attachment.preview ?? undefined,
      previewName: attachment.preview ? 'preview.webp' : undefined,
    })))
  }, [agent.id])
  const reportError = useCallback((message: string) => notify(message, true), [notify])
  const hasChildren = hasChildAgents(agents, agent.id)
  const tps = conversation.tps ?? (agent.latestTps > 0 ? agent.latestTps : null)
  const cacheRate = agent.latestCacheHitRate > 0 ? `${Math.round(agent.latestCacheHitRate * 100)}%` : null

  return <section className="agent-panel" aria-label={`${agent.name} 的对话`}>
    <header className="panel-header">
      <div className="panel-title-block">
        <div className="panel-title-row"><span className={cn('panel-status-dot', `actor-${agent.actorState.toLowerCase()}`)} /><h2>{agent.name}</h2>{agent.autoMode && <Badge variant="secondary">自动</Badge>}{agent.archived && <Badge variant="outline">已归档</Badge>}</div>
        <div className="panel-meta-row"><span>{agent.modelId}</span><Button variant="link" className="panel-cwd" title={`浏览 ${agent.cwd}`} onClick={() => onOpenFiles(agent)}><FolderCode />{agent.cwd}</Button></div>
      </div>
      <div className="panel-header-actions">
        {(tps !== null || cacheRate) && <div className="panel-inference-stats">{tps !== null && <span><strong>{tps.toFixed(1)}</strong> tok/s</span>}{cacheRate && <span>缓存 {cacheRate}</span>}</div>}
        <span className={`panel-connection connection-${conversation.connection}`} title={conversation.connectionError ?? conversation.connection} />
        <Button variant="ghost" size="icon-sm" aria-label="关闭分屏" onClick={() => closeAgent(agent.id)}><X /></Button>
        <AgentActions agent={agent} hasChildren={hasChildren} hasPendingTools={conversation.asyncToolCalls.length > 0} onUpdated={upsertAgent} onDeleted={closeAgent} onConfigure={onConfigure} onError={reportError} />
      </div>
    </header>
    <div className="actor-toolbar"><span>{actorLabels[agent.actorState]}</span><div><Button variant="ghost" size="sm" onClick={() => onCacheHeartbeat(agent)}><HeartPulse />缓存保活{agent.maxCacheHeartbeatTime ? ' · 已设置' : ''}</Button><AgentCommandButtons agent={agent} onError={reportError} /></div></div>
    {agent.error && <div className="agent-error"><strong>Agent 错误</strong><span>{agent.error}</span></div>}
    <AsyncToolList agentId={agent.id} calls={conversation.asyncToolCalls} onError={reportError} />
    <InteractionList agentId={agent.id} interactions={[...conversation.interactions]} onError={reportError} />
    <MessageList store={store} state={conversation} onError={reportError} />
    <div className="composer-wrap"><MemoComposer agent={agent} providers={providers} settings={settings} disabled={agent.archived} onSubmit={onSubmit} /></div>
  </section>
}
