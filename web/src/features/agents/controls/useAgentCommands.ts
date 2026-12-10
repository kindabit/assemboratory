import { useCallback, useRef, useState } from 'react'

import { commandAgent } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { AgentCommand } from '@/types/contract'

export interface AgentCommands {
  /** 正在发送的命令；没有在发送时为 null。 */
  pending: AgentCommand | null
  run(command: AgentCommand): Promise<void>
}

/** 发送 Pause / Resume / Stop；同一时间只允许一条命令在途。 */
export function useAgentCommands(agentId: string, onError: (message: string) => void): AgentCommands {
  const [pending, setPending] = useState<AgentCommand | null>(null)
  const pendingRef = useRef<AgentCommand | null>(null)

  const run = useCallback(
    async (command: AgentCommand) => {
      if (pendingRef.current !== null) {
        return
      }
      pendingRef.current = command
      setPending(command)
      try {
        await commandAgent(agentId, command)
      } catch (error) {
        onError(`命令发送失败：${errorMessage(error)}`)
      } finally {
        pendingRef.current = null
        setPending(null)
      }
    },
    [agentId, onError],
  )

  return { pending, run }
}
