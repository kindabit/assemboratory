import { IconButton } from '@/components/ui'
import { availableAgentCommands } from '@/features/agents/model'
import type { Agent } from '@/types/contract'

import { AgentCommandIcon } from './AgentCommandIcon'
import { useAgentCommands } from './useAgentCommands'

/** 分屏标题栏里的运行控制：只显示当前状态下可用的命令。 */
export function AgentCommandButtons({ agent, onError }: { agent: Agent; onError(message: string): void }) {
  const { pending, run } = useAgentCommands(agent.id, onError)
  const commands = availableAgentCommands(agent)

  if (commands.length === 0) {
    return null
  }

  return (
    <>
      {commands.map(({ command, label }) => (
        <IconButton key={command} label={label} disabled={pending !== null} onClick={() => void run(command)}>
          <AgentCommandIcon command={command} />
        </IconButton>
      ))}
    </>
  )
}
