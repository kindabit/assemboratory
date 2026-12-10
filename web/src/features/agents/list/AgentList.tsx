import { useMemo, type CSSProperties } from 'react'
import { ChevronRight } from 'lucide-react'

import { Badge, StatusDot } from '@/components/ui'
import { cn } from '@/lib/utils'
import type { Agent } from '@/types/contract'
import { actorStateTone, buildAgentTreeRows } from '../model'
import { sharedAgentTreeStore, useAgentCollapsed } from '../store'
import { AgentMenu } from './AgentMenu'
import './agent-list.css'

export interface AgentListProps {
  agents: readonly Agent[]
  openAgentIds: readonly string[]
  onOpen(agentId: string): void
  onClose(agentId: string): void
  onOpenFiles(agent: Agent): void
  onConfigure(agent: Agent): void
  onCacheHeartbeat(agent: Agent): void
}

/** 侧栏里的 Agent 树：点击打开分屏，右侧按钮展开该 Agent 的操作菜单。 */
export function AgentList({ agents, openAgentIds, onOpen, onClose, onOpenFiles, onConfigure, onCacheHeartbeat }: AgentListProps) {
  const collapsedIds = useAgentCollapsed(sharedAgentTreeStore)
  const rows = useMemo(() => buildAgentTreeRows(agents, collapsedIds), [agents, collapsedIds])
  const openIds = useMemo(() => new Set(openAgentIds), [openAgentIds])

  if (rows.length === 0) {
    return (
      <p className="agent-list-empty">
        还没有 Agent。
        <br />
        从预设创建一个工作上下文。
      </p>
    )
  }

  return (
    <nav aria-label="Agent 列表">
      <ul className="agent-list">
        {rows.map(({ agent, depth, hasChildren, collapsed }) => {
          const isOpen = openIds.has(agent.id)
          return (
            <li
              className={cn('agent-item', isOpen && 'is-open', agent.archived && 'is-archived')}
              style={{ '--agent-depth': depth } as CSSProperties}
              key={agent.id}
            >
              {hasChildren ? (
                <button
                  className="agent-item__toggle"
                  aria-label={collapsed ? `展开 ${agent.name}` : `折叠 ${agent.name}`}
                  aria-expanded={!collapsed}
                  onClick={() => sharedAgentTreeStore.toggle(agent.id)}
                >
                  <ChevronRight className={cn(!collapsed && 'is-expanded')} aria-hidden="true" />
                </button>
              ) : (
                <span className="agent-item__toggle" />
              )}
              <button className="agent-item__main" aria-current={isOpen ? 'true' : undefined} onClick={() => onOpen(agent.id)}>
                <StatusDot tone={actorStateTone(agent.actorState)} />
                <span className="agent-item__copy">
                  <strong>{agent.name}</strong>
                  <small>{agent.modelId}</small>
                </span>
                {agent.archived ? <Badge variant="outline">已归档</Badge> : null}
              </button>
              <AgentMenu
                agent={agent}
                isOpen={isOpen}
                onTogglePane={() => (isOpen ? onClose(agent.id) : onOpen(agent.id))}
                onOpenFiles={() => onOpenFiles(agent)}
                onConfigure={() => onConfigure(agent)}
                onCacheHeartbeat={() => onCacheHeartbeat(agent)}
              />
            </li>
          )
        })}
      </ul>
    </nav>
  )
}
