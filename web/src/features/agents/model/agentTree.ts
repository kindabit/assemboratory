import type { Agent } from '@/types/contract'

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
    if (
      parentId !== null &&
      parentId !== agent.id &&
      ids.has(parentId)
    ) {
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

  const visit = (agent: Agent, depth: number): void => {
    if (visited.has(agent.id)) {
      return
    }
    visited.add(agent.id)
    const childNodes = children.get(agent.id) ?? []
    const collapsed = collapsedIds.has(agent.id)
    rows.push({
      agent,
      depth,
      hasChildren: childNodes.length > 0,
      collapsed,
    })
    for (const child of childNodes) {
      if (collapsed) {
        markSubtree(child)
      } else {
        visit(child, depth + 1)
      }
    }
  }

  const markSubtree = (agent: Agent): void => {
    if (visited.has(agent.id)) {
      return
    }
    visited.add(agent.id)
    for (const child of children.get(agent.id) ?? []) {
      markSubtree(child)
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

export function hasChildAgents(
  agents: readonly Agent[],
  agentId: string,
): boolean {
  return agents.some((agent) => agent.parentId === agentId)
}

/** 收集从 `agentId` 开始的所有后代 ID（不含自身）。 */
export function collectDescendantIds(
  agents: readonly Agent[],
  agentId: string,
): Set<string> {
  const children = new Map<string, string[]>()
  for (const agent of agents) {
    if (agent.parentId === null || agent.parentId === agent.id) {
      continue
    }
    const siblings = children.get(agent.parentId)
    if (siblings === undefined) {
      children.set(agent.parentId, [agent.id])
    } else {
      siblings.push(agent.id)
    }
  }

  const result = new Set<string>()
  const pending = [...(children.get(agentId) ?? [])]
  while (pending.length > 0) {
    const id = pending.pop()
    if (id === undefined || result.has(id)) {
      continue
    }
    result.add(id)
    pending.push(...(children.get(id) ?? []))
  }
  return result
}

/**
 * 判断把 `agentId` 的父级改为 `parentId` 是否会形成循环。
 * 供未来的父级编辑/创建子 Agent UI 使用。
 */
export function wouldCreateAgentCycle(
  agents: readonly Agent[],
  agentId: string,
  parentId: string | null,
): boolean {
  if (parentId === null) {
    return false
  }
  if (parentId === agentId) {
    return true
  }
  const byId = new Map(agents.map((agent) => [agent.id, agent]))
  let current: string | null = parentId
  const visited = new Set<string>()
  while (current !== null) {
    if (current === agentId) {
      return true
    }
    if (visited.has(current)) {
      return false
    }
    visited.add(current)
    current = byId.get(current)?.parentId ?? null
  }
  return false
}
