/**
 * Agent 树的折叠状态外部 store。
 *
 * 树结构本身由 `buildAgentTreeRows` 纯函数根据 Agent 列表计算；这里只保存
 * 用户交互产生的折叠集合。UI 可以把它作为本地 store 使用，也可以把折叠
 * 状态提升到应用层。
 */
export interface AgentTreeSnapshot {
  readonly collapsedIds: ReadonlySet<string>
  readonly revision: number
}

export class AgentTreeStore {
  private snapshot: AgentTreeSnapshot = {
    collapsedIds: new Set(),
    revision: 0,
  }
  private readonly listeners = new Set<() => void>()

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  readonly getSnapshot = (): AgentTreeSnapshot => this.snapshot

  isCollapsed(agentId: string): boolean {
    return this.snapshot.collapsedIds.has(agentId)
  }

  setCollapsed(agentId: string, collapsed: boolean): void {
    const current = this.snapshot.collapsedIds
    if (current.has(agentId) === collapsed) {
      return
    }
    const next = new Set(current)
    if (collapsed) {
      next.add(agentId)
    } else {
      next.delete(agentId)
    }
    this.commit(next)
  }

  toggle(agentId: string): void {
    this.setCollapsed(agentId, !this.isCollapsed(agentId))
  }

  collapseAll(agentIds: Iterable<string>): void {
    this.commit(new Set(agentIds))
  }

  expandAll(): void {
    if (this.snapshot.collapsedIds.size === 0) {
      return
    }
    this.commit(new Set())
  }

  private commit(collapsedIds: ReadonlySet<string>): void {
    this.snapshot = {
      collapsedIds,
      revision: this.snapshot.revision + 1,
    }
    for (const listener of this.listeners) {
      listener()
    }
  }
}

export const sharedAgentTreeStore = new AgentTreeStore()
