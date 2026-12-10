import { Pause, Play, Square } from 'lucide-react'

import type { AgentCommand } from '@/types/contract'

const COMMAND_ICONS = {
  Pause: Pause,
  Resume: Play,
  Stop: Square,
} as const

export function AgentCommandIcon({ command }: { command: AgentCommand }) {
  const Icon = COMMAND_ICONS[command]
  return <Icon aria-hidden="true" />
}
