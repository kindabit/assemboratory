/**
 * Agent 树的折叠状态外部 store。
 *
 * 树结构本身由 `buildAgentTreeRows` 纯函数根据 Agent 列表计算；这里只保存
 * 用户交互产生的折叠集合。
 */
export interface AgentTreeSnapshot {
  readonly collapsedIds: ReadonlySet<string>
}

export class AgentTreeStore {
  private snapshot: AgentTreeSnapshot = { collapsedIds: new Set() }
  private readonly listeners = new Set<() => void>()

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  readonly getSnapshot = (): AgentTreeSnapshot => this.snapshot

  toggle(agentId: string): void {
    const next = new Set(this.snapshot.collapsedIds)
    if (!next.delete(agentId)) {
      next.add(agentId)
    }
    this.snapshot = { collapsedIds: next }
    for (const listener of this.listeners) {
      listener()
    }
  }
}

export const sharedAgentTreeStore = new AgentTreeStore()
