import { ChevronRight, ExternalLink } from 'lucide-react'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import { buildAgentTreeRows } from '../model'
import { sharedAgentTreeStore, useAgentTreeSnapshot } from '../store'
import type { Agent } from '@/types/contract'
import './agent-tree.css'

export function AgentTreeView({ agents, openAgentIds, onOpen }: { agents: readonly Agent[]; openAgentIds: readonly string[]; onOpen(agentId: string): void }) {
  const { collapsedIds } = useAgentTreeSnapshot(sharedAgentTreeStore)
  const rows = buildAgentTreeRows(agents, collapsedIds)
  if (rows.length === 0) return <div className="agent-tree-empty">还没有 Agent。<br />从预设创建一个工作上下文。</div>
  return <nav className="agent-tree" aria-label="Agent 列表">{rows.map(({ agent, depth, hasChildren, collapsed }) => <div className="agent-tree-row" style={{ '--agent-depth': depth } as React.CSSProperties} key={agent.id}>
    {hasChildren ? <button className="agent-tree-toggle" aria-label={collapsed ? `展开 ${agent.name}` : `折叠 ${agent.name}`} aria-expanded={!collapsed} onClick={() => sharedAgentTreeStore.toggle(agent.id)}><ChevronRight className={cn(!collapsed && 'rotate-90')} /></button> : <span className="agent-tree-toggle-placeholder" />}
    <Button variant="ghost" className={cn('agent-tree-item', openAgentIds.includes(agent.id) && 'is-open', agent.archived && 'is-archived')} onClick={() => onOpen(agent.id)}>
      <span className={cn('agent-status-dot', `agent-status-${agent.actorState.toLowerCase()}`)} />
      <span className="agent-tree-copy"><span><strong>{agent.name}</strong>{agent.archived && <Badge variant="outline">已归档</Badge>}</span><small>{agent.modelId}</small></span>
      <ExternalLink className="agent-open-icon" />
    </Button>
  </div>)}</nav>
}
