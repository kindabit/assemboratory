import type { Agent, AgentCommand } from '@/types/contract'

export interface AgentTreeRow {
  readonly agent: Agent
  readonly depth: number
  readonly hasChildren: boolean
  readonly collapsed: boolean
}

const EMPTY_COLLAPSED: ReadonlySet<string> = new Set()

/**
 * 构建 Agent 树的可见行（先序）。
 *
 * - 父节点晚于子节点到达也能正确挂接；
 * - 孤儿的父 ID 不存在、父 ID 等于自身时作为根节点；
 * - 损坏数据里的循环没有根，兜底遍历保证每个 Agent 恰好出现一次；
 * - 归档不拆树：父级归档后子级仍保留在原层级。
 */
export function buildAgentTreeRows(
  agents: readonly Agent[],
  collapsedIds: ReadonlySet<string> = EMPTY_COLLAPSED,
): AgentTreeRow[] {
  const ids = new Set(agents.map((agent) => agent.id))
  const roots: Agent[] = []
  const children = new Map<string, Agent[]>()

  for (const agent of agents) {
    const parentId = agent.parentId
    if (parentId !== null && parentId !== agent.id && ids.has(parentId)) {
      const siblings = children.get(parentId)
      if (siblings === undefined) {
        children.set(parentId, [agent])
      } else {
        siblings.push(agent)
      }
    } else {
      roots.push(agent)
    }
  }

  const rows: AgentTreeRow[] = []
  const visited = new Set<string>()

  const markSubtree = (agent: Agent): void => {
    if (visited.has(agent.id)) {
      return
    }
    visited.add(agent.id)
    for (const child of children.get(agent.id) ?? []) {
      markSubtree(child)
    }
  }

  const visit = (agent: Agent, depth: number): void => {
    if (visited.has(agent.id)) {
      return
    }
    visited.add(agent.id)
    const childNodes = children.get(agent.id) ?? []
    const collapsed = collapsedIds.has(agent.id)
    rows.push({ agent, depth, hasChildren: childNodes.length > 0, collapsed })
    for (const child of childNodes) {
      if (collapsed) {
        markSubtree(child)
      } else {
        visit(child, depth + 1)
      }
    }
  }

  for (const root of roots) {
    visit(root, 0)
  }
  // 循环引用没有根；从任意未访问节点开始兜底。
  for (const agent of agents) {
    if (!visited.has(agent.id)) {
      visit(agent, 0)
    }
  }
  return rows
}

export function hasChildAgents(agents: readonly Agent[], agentId: string): boolean {
  return agents.some((agent) => agent.parentId === agentId)
}

export interface AgentCommandOption {
  command: AgentCommand
  label: string
}

/** 当前状态下允许发送的命令：运行中可以暂停，暂停或停止后可以恢复，Actor 存活时可以停止。 */
export function availableAgentCommands(agent: Pick<Agent, 'actorState' | 'actorRunning'>): AgentCommandOption[] {
  const commands: AgentCommandOption[] = []
  if (agent.actorState === 'Running') {
    commands.push({ command: 'Pause', label: '暂停' })
  }
  if (agent.actorState === 'Paused' || agent.actorState === 'Stopped') {
    commands.push({ command: 'Resume', label: '恢复' })
  }
  if (agent.actorRunning) {
    commands.push({ command: 'Stop', label: '停止' })
  }
  return commands
}
