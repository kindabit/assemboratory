import { describe, expect, it } from 'vitest'

import type { ActorState, Agent } from '@/types/contract'

import { availableAgentCommands, buildAgentTreeRows, hasChildAgents } from './agentTree'

function agent(
  id: string,
  parentId: string | null = null,
  archived = false,
): Agent {
  return {
    id,
    parentId,
    name: id,
    archived,
  } as unknown as Agent
}

function layout(agents: Agent[], collapsed = new Set<string>()) {
  return buildAgentTreeRows(agents, collapsed).map((row) => ({
    id: row.agent.id,
    depth: row.depth,
  }))
}

describe('buildAgentTreeRows', () => {
  it('父节点晚于子节点到达时仍按先序输出', () => {
    const agents = [
      agent('grandchild', 'child'),
      agent('root'),
      agent('child', 'root'),
      agent('other'),
    ]
    expect(layout(agents)).toEqual([
      { id: 'root', depth: 0 },
      { id: 'child', depth: 1 },
      { id: 'grandchild', depth: 2 },
      { id: 'other', depth: 0 },
    ])
    const rows = buildAgentTreeRows(agents)
    expect(rows[0]?.hasChildren).toBe(true)
    expect(rows[2]?.hasChildren).toBe(false)
  })

  it('折叠子树不下沉为兜底根节点', () => {
    const agents = [
      agent('root'),
      agent('child', 'root'),
      agent('grandchild', 'child'),
      agent('other'),
    ]
    const rows = buildAgentTreeRows(
      agents,
      new Set(['root']),
    )
    expect(rows.map((row) => row.agent.id)).toEqual(['root', 'other'])
    expect(rows[0]?.collapsed).toBe(true)
    expect(rows[0]?.hasChildren).toBe(true)
    expect(buildAgentTreeRows(agents)).toHaveLength(4)
  })

  it('归档不拆树', () => {
    const agents = [
      agent('archived-parent', null, true),
      agent('active-child', 'archived-parent'),
      agent('archived-child', 'active-child', true),
    ]
    const rows = buildAgentTreeRows(agents)
    expect(rows.map((row) => [row.agent.id, row.depth])).toEqual([
      ['archived-parent', 0],
      ['active-child', 1],
      ['archived-child', 2],
    ])
    expect(rows.map((row) => row.agent.archived)).toEqual([
      true,
      false,
      true,
    ])
  })

  it('孤儿、自引用与循环都不会隐藏 Agent', () => {
    const agents = [
      agent('archived-parent', null, true),
      agent('active-child', 'archived-parent'),
      agent('orphan', 'missing'),
      agent('self', 'self'),
      agent('cycle-a', 'cycle-b'),
      agent('cycle-b', 'cycle-a'),
    ]
    const rows = buildAgentTreeRows(agents)
    expect(rows.map((row) => [row.agent.id, row.depth])).toEqual([
      ['archived-parent', 0],
      ['active-child', 1],
      ['orphan', 0],
      ['self', 0],
      ['cycle-a', 0],
      ['cycle-b', 1],
    ])
    expect(rows).toHaveLength(agents.length)
  })
})

describe('Agent 关系辅助函数', () => {
  const agents = [agent('root'), agent('child', 'root')]

  it('识别直接子级', () => {
    expect(hasChildAgents(agents, 'root')).toBe(true)
    expect(hasChildAgents(agents, 'child')).toBe(false)
  })

  it('只提供当前状态下可用的命令', () => {
    const commands = (actorState: string, actorRunning: boolean) =>
      availableAgentCommands({ actorState: actorState as ActorState, actorRunning }).map((option) => option.command)

    expect(commands('NoActor', false)).toEqual([])
    expect(commands('Running', true)).toEqual(['Pause', 'Stop'])
    expect(commands('Paused', true)).toEqual(['Resume', 'Stop'])
    expect(commands('Stopped', false)).toEqual(['Resume'])
    expect(commands('Pausing', true)).toEqual(['Stop'])
  })
})
