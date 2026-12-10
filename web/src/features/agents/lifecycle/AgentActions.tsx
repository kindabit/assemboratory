import { useState } from 'react'
import { Archive, ArchiveRestore, MoreHorizontal, Settings2, Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { archiveAgent, commandAgent, deleteAgent, unarchiveAgent } from '@/lib/api'
import type { Agent, AgentCommand } from '@/types/contract'

interface AgentActionsProps {
  agent: Agent
  hasChildren: boolean
  hasPendingTools: boolean
  onUpdated(agent: Agent): void
  onDeleted(agentId: string): void
  onConfigure(agent: Agent): void
  onError(message: string): void
}

export function AgentActions({ agent, hasChildren, hasPendingTools, onUpdated, onDeleted, onConfigure, onError }: AgentActionsProps) {
  const [busy, setBusy] = useState(false)

  async function toggleArchive() {
    if (busy) return
    setBusy(true)
    try {
      onUpdated(await (agent.archived ? unarchiveAgent(agent.id) : archiveAgent(agent.id)))
    } catch (error) { onError(`状态更新失败：${error instanceof Error ? error.message : String(error)}`) }
    finally { setBusy(false) }
  }

  async function remove() {
    if (!window.confirm('永久删除此 Agent 及全部历史？此操作不可撤销。')) return
    setBusy(true)
    try {
      await deleteAgent(agent.id)
      onDeleted(agent.id)
    } catch (error) { onError(`删除失败：${error instanceof Error ? error.message : String(error)}`) }
    finally { setBusy(false) }
  }

  return <DropdownMenu>
    <DropdownMenuTrigger disabled={busy} render={<Button variant="ghost" size="icon-sm" aria-label="Agent 操作" disabled={busy} />}><MoreHorizontal /></DropdownMenuTrigger>
    <DropdownMenuContent align="end">
      <DropdownMenuItem disabled={agent.actorRunning || agent.archived || busy} onClick={() => onConfigure(agent)}><Settings2 />配置模型与网络</DropdownMenuItem>
      <DropdownMenuItem disabled={busy || (!agent.archived && (agent.actorRunning || hasPendingTools))} onClick={() => void toggleArchive()}>
        {agent.archived ? <ArchiveRestore /> : <Archive />}{agent.archived ? '解除归档' : '归档 Agent'}
      </DropdownMenuItem>
      <DropdownMenuItem className="text-destructive" disabled={busy || !agent.archived || hasChildren} onClick={() => void remove()}><Trash2 />永久删除</DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>
}

export function AgentCommandButtons({ agent, onError }: { agent: Agent; onError(message: string): void }) {
  const [busy, setBusy] = useState<AgentCommand | null>(null)
  async function run(command: AgentCommand) {
    if (busy) return
    setBusy(command)
    try { await commandAgent(agent.id, command) }
    catch (error) { onError(`命令发送失败：${error instanceof Error ? error.message : String(error)}`) }
    finally { setBusy(null) }
  }
  return <div className="agent-command-buttons">
    {agent.actorState === 'Running' && <Button variant="ghost" size="sm" disabled={busy !== null} onClick={() => void run('Pause')}>暂停</Button>}
    {(agent.actorState === 'Paused' || agent.actorState === 'Stopped') && <Button variant="ghost" size="sm" disabled={busy !== null} onClick={() => void run('Resume')}>恢复</Button>}
    {agent.actorRunning && <Button variant="ghost" size="sm" disabled={busy !== null} onClick={() => void run('Stop')}>停止</Button>}
  </div>
}
