import { useCallback, useState } from 'react'
import { Archive, ArchiveRestore, FolderCode, HeartPulse, MoreHorizontal, PanelRightClose, PanelRightOpen, Settings2, Trash2 } from 'lucide-react'

import { useToast } from '@/app/toast/toastContext'
import { useHasPendingTools } from '@/app/workspace/useHasPendingTools'
import { useWorkspace } from '@/app/workspace/workspaceContext'
import { ConfirmDialog, DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger, IconButton } from '@/components/ui'
import { archiveAgent, deleteAgent, unarchiveAgent } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { Agent } from '@/types/contract'
import { AgentCommandIcon } from '../controls/AgentCommandIcon'
import { useAgentCommands } from '../controls/useAgentCommands'
import { availableAgentCommands, hasChildAgents } from '../model'

export interface AgentMenuProps {
  agent: Agent
  /** 该 Agent 的分屏是否已打开。 */
  isOpen: boolean
  onTogglePane(): void
  onOpenFiles(): void
  onConfigure(): void
  onCacheHeartbeat(): void
}

/** Agent 列表项里的操作菜单：分屏、运行控制、文件、配置、缓存保活、归档与删除。 */
export function AgentMenu({ agent, isOpen, onTogglePane, onOpenFiles, onConfigure, onCacheHeartbeat }: AgentMenuProps) {
  const { workspace, agents } = useWorkspace()
  const { notify } = useToast()
  const [busy, setBusy] = useState(false)
  const [confirmingDelete, setConfirmingDelete] = useState(false)
  const reportError = useCallback((message: string) => notify(message, true), [notify])
  const { pending: commandPending, run: runCommand } = useAgentCommands(agent.id, reportError)

  const commands = availableAgentCommands(agent)
  const hasChildren = hasChildAgents(agents, agent.id)
  const hasPendingTools = useHasPendingTools(agent.id)
  const disabled = busy || commandPending !== null

  async function toggleArchive() {
    if (disabled) {
      return
    }
    setBusy(true)
    try {
      workspace.upsertAgent(await (agent.archived ? unarchiveAgent(agent.id) : archiveAgent(agent.id)))
    } catch (error) {
      reportError(`状态更新失败：${errorMessage(error)}`)
    } finally {
      setBusy(false)
    }
  }

  async function remove() {
    if (busy) {
      return
    }
    setBusy(true)
    try {
      await deleteAgent(agent.id)
      workspace.removeAgent(agent.id)
      setConfirmingDelete(false)
    } catch (error) {
      reportError(`删除失败：${errorMessage(error)}`)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger render={<IconButton className="agent-item__menu" label={`${agent.name} 的操作`} tooltip={false} />}>
          <MoreHorizontal />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onClick={onTogglePane}>
            {isOpen ? <PanelRightClose /> : <PanelRightOpen />}
            {isOpen ? '关闭分屏' : '打开分屏'}
          </DropdownMenuItem>
          {commands.map(({ command, label }) => (
            <DropdownMenuItem key={command} disabled={disabled} onClick={() => void runCommand(command)}>
              <AgentCommandIcon command={command} />
              {label}
            </DropdownMenuItem>
          ))}

          <DropdownMenuSeparator />
          <DropdownMenuItem onClick={onOpenFiles}>
            <FolderCode />
            浏览文件
          </DropdownMenuItem>
          <DropdownMenuItem disabled={disabled || agent.actorRunning || agent.archived} onClick={onConfigure}>
            <Settings2 />
            配置模型与网络
          </DropdownMenuItem>
          <DropdownMenuItem onClick={onCacheHeartbeat}>
            <HeartPulse />
            缓存保活{agent.maxCacheHeartbeatTime ? ' · 已设置' : ''}
          </DropdownMenuItem>

          <DropdownMenuSeparator />
          <DropdownMenuItem disabled={disabled || (!agent.archived && (agent.actorRunning || hasPendingTools))} onClick={() => void toggleArchive()}>
            {agent.archived ? <ArchiveRestore /> : <Archive />}
            {agent.archived ? '解除归档' : '归档 Agent'}
          </DropdownMenuItem>
          <DropdownMenuItem className="text-destructive" disabled={disabled || !agent.archived || hasChildren} onClick={() => setConfirmingDelete(true)}>
            <Trash2 />
            永久删除
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>

      <ConfirmDialog
        open={confirmingDelete}
        onOpenChange={setConfirmingDelete}
        title="永久删除 Agent？"
        description={`“${agent.name}”及其全部对话历史会被永久删除，此操作不可撤销。`}
        confirmLabel={busy ? '删除中…' : '永久删除'}
        tone="destructive"
        busy={busy}
        onConfirm={() => void remove()}
      />
    </>
  )
}
