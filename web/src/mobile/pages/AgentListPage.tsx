import { useMemo, useRef, useState } from 'react'
import { FolderCode, MoreHorizontal, Plus, Sparkle } from 'lucide-react'

import { useWorkspace } from '@/app/workspace/workspaceContext'
import { Badge, connectionLabel, EmptyState, Notice, StatusDot } from '@/components/ui'
import { DESKTOP_BASE } from '@/entry'
import { actorStateLabel, actorStateTone, buildAgentTreeRows } from '@/features/agents/model'
import { useStoreSelector } from '@/lib/useStoreSelector'
import { AgentSettingsSheet } from '@/mobile/agents/AgentSettingsSheet'
import { FullscreenButton } from '@/mobile/components/FullscreenButton'
import { PageHeader } from '@/mobile/components/PageHeader'
import { PageLoading } from '@/mobile/components/PageState'
import { TouchButton, TouchIconButton } from '@/mobile/components/TouchButton'
import { useScrollRestoration } from '@/mobile/hooks/useScrollRestoration'
import { chatHref, createAgentHref, useMobileNavigate } from '@/mobile/router'
import './pages.css'

/** 首页：Agent 列表与新建入口。 */
export function AgentListPage() {
  const { workspace, agents, initialized, serverConnection } = useWorkspace()
  const error = useStoreSelector(workspace, (state) => state.error)
  const navigate = useMobileNavigate()
  const rows = useMemo(() => buildAgentTreeRows(agents), [agents])
  const bodyRef = useRef<HTMLDivElement>(null)
  useScrollRestoration(bodyRef, 'agents')
  const [settingsAgentId, setSettingsAgentId] = useState<string | null>(null)
  const settingsAgent = settingsAgentId === null ? null : (agents.find((agent) => agent.id === settingsAgentId) ?? null)

  const connected = serverConnection === 'connected'
  const subtitle = !initialized ? '正在连接服务器…' : connected ? `${agents.length} 个 Agent` : connectionLabel(serverConnection)

  return (
    <div className="m-page">
      <PageHeader title="Assemboratory" leading={<Sparkle aria-hidden="true" />} subtitle={subtitle} actions={<FullscreenButton />} />

      <div className="m-page__body" ref={bodyRef}>
        {initialized && !connected ? (
          <Notice className="m-page__notice" tone="warning">
            {connectionLabel(serverConnection)}
            {error ? `：${error}` : ''}
          </Notice>
        ) : null}

        {!initialized ? (
          <PageLoading label="正在恢复工作区…" />
        ) : rows.length === 0 ? (
          <EmptyState icon={<Sparkle />} title="还没有 Agent" description="创建一个 Agent，让它在指定的工作目录里开始工作。" className="m-empty">
            <TouchButton variant="primary" onClick={() => navigate(createAgentHref())}>
              <Plus aria-hidden="true" />
              新建 Agent
            </TouchButton>
          </EmptyState>
        ) : (
          <ul className="m-agent-list" aria-label="Agent 列表">
            {rows.map(({ agent, depth }) => (
              <li className="m-agent-item" key={agent.id} data-child={depth > 0 ? '' : undefined} style={{ marginLeft: `${Math.min(depth, 3) * 0.875}rem` }}>
                <button type="button" className="m-agent-card" onClick={() => navigate(chatHref(agent.id))}>
                  <span className="m-agent-card__head">
                    <StatusDot tone={actorStateTone(agent.actorState)} />
                    <strong>{agent.name}</strong>
                    {agent.autoMode ? <Badge variant="secondary">自动</Badge> : null}
                    {agent.archived ? <Badge variant="outline">已归档</Badge> : null}
                  </span>
                  <span className="m-agent-card__meta">
                    {actorStateLabel(agent.actorState)}
                    <span className="m-agent-card__model">{agent.modelId}</span>
                  </span>
                  <span className="m-agent-card__cwd">
                    <FolderCode aria-hidden="true" />
                    <span>{agent.cwd}</span>
                  </span>
                </button>
                <TouchIconButton className="m-agent-item__more" label={`${agent.name} 的更多操作`} onClick={() => setSettingsAgentId(agent.id)}>
                  <MoreHorizontal aria-hidden="true" />
                </TouchIconButton>
              </li>
            ))}
          </ul>
        )}

        <p className="m-page__foot">
          <a className="m-link" href={DESKTOP_BASE}>
            切换到桌面版
          </a>
        </p>
      </div>

      <div className="m-bottom-bar">
        <TouchButton variant="primary" block onClick={() => navigate(createAgentHref())}>
          <Plus aria-hidden="true" />
          新建 Agent
        </TouchButton>
      </div>

      <AgentSettingsSheet agent={settingsAgent} onClose={() => setSettingsAgentId(null)} />
    </div>
  )
}
