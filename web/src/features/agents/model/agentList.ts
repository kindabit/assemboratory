import type { Agent } from '@/types/contract'

/** 按 ID 更新或追加 Agent；相同对象引用时返回原数组。 */
export function upsertAgent(
  agents: readonly Agent[],
  agent: Agent,
): readonly Agent[] {
  const index = agents.findIndex((item) => item.id === agent.id)
  if (index === -1) {
    return [...agents, agent]
  }
  if (agents[index] === agent) {
    return agents
  }
  const next = [...agents]
  next[index] = agent
  return next
}

/** 删除 Agent；不存在时返回原数组。 */
export function removeAgent(
  agents: readonly Agent[],
  agentId: string,
): readonly Agent[] {
  const next = agents.filter((agent) => agent.id !== agentId)
  return next.length === agents.length ? agents : next
}

export function findAgent(
  agents: readonly Agent[],
  agentId: string,
): Agent | undefined {
  return agents.find((agent) => agent.id === agentId)
}
