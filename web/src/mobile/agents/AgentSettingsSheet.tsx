import { useCallback } from 'react'
import { HeartPulse, Settings2 } from 'lucide-react'

import { useToast } from '@/app/toast/toastContext'
import { actorStateLabel, AgentCommandIcon, useAgentCommands } from '@/features/agents'
import { availableAgentCommands } from '@/features/agents/model'
import { BottomSheet } from '@/mobile/components/BottomSheet'
import { agentConfigHref, cacheHeartbeatHref, useMobileNavigate } from '@/mobile/router'
import type { Agent } from '@/types/contract'

export interface AgentSettingsSheetProps {
  /** `null` 表示关闭。 */
  agent: Agent | null
  onClose(): void
}

/** 单个 Agent 的操作面板：运行控制、配置模型与网络、缓存保活。对话页和列表页共用。 */
export function AgentSettingsSheet({ agent, onClose }: AgentSettingsSheetProps) {
  return (
    <BottomSheet
      open={agent !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose()
        }
      }}
      title={agent?.name ?? ''}
      description={agent ? `${actorStateLabel(agent.actorState)} · ${agent.modelId}` : undefined}
    >
      {agent ? <AgentSettingsActions agent={agent} onClose={onClose} /> : null}
    </BottomSheet>
  )
}

function AgentSettingsActions({ agent, onClose }: { agent: Agent; onClose(): void }) {
  const navigate = useMobileNavigate()
  const { notify } = useToast()
  const reportError = useCallback((message: string) => notify(message, true), [notify])
  const { pending, run } = useAgentCommands(agent.id, reportError)

  const commands = availableAgentCommands(agent)
  const configLocked = agent.actorRunning || agent.archived
  const open = (href: string) => {
    onClose()
    navigate(href)
  }

  return (
    <ul className="m-sheet-list">
      {commands.map(({ command, label }) => (
        <li key={command}>
          <button
            type="button"
            className="m-sheet-option"
            disabled={pending !== null}
            onClick={() => {
              onClose()
              void run(command)
            }}
          >
            <AgentCommandIcon command={command} />
            <span className="m-sheet-option__copy">
              <strong>{label}</strong>
            </span>
          </button>
        </li>
      ))}
      {commands.length > 0 ? <li className="m-sheet-separator" role="separator" /> : null}

      <li>
        <button type="button" className="m-sheet-option" disabled={configLocked} onClick={() => open(agentConfigHref(agent.id))}>
          <Settings2 aria-hidden="true" />
          <span className="m-sheet-option__copy">
            <strong>配置模型与网络</strong>
            <small>{configLocked ? '运行中或已归档时不能修改' : '模型、API Key、超时、重试与自动审批'}</small>
          </span>
        </button>
      </li>
      <li>
        <button type="button" className="m-sheet-option" onClick={() => open(cacheHeartbeatHref(agent.id))}>
          <HeartPulse aria-hidden="true" />
          <span className="m-sheet-option__copy">
            <strong>缓存保活</strong>
            <small>{agent.maxCacheHeartbeatTime === null ? '未设置' : '已设置'}</small>
          </span>
        </button>
      </li>
    </ul>
  )
}
