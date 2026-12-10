import { describe, expect, it } from 'vitest'

import {
  ContractError,
  fromWire,
  parseAgent,
  parseAgentEvent,
  parseAgentSnapshot,
  parseDirectoryListing,
  parseProvider,
  parseServerEvent,
  parseUsageStatisticsPage,
} from './contract'
import type { Agent, ModelDelta, Provider } from './contract'

describe('fromWire', () => {
  it('把 snake_case 递归转换为 camelCase，并保留 externally-tagged 变体名', () => {
    const parsed = fromWire<{
      created_at: number
      nested: { cache_hit_tokens: number }
      NewInbox: { inbox_id: number }
    }>({
      created_at: 1,
      nested: { cache_hit_tokens: 2 },
      NewInbox: { inbox_id: 3 },
    })

    expect(parsed).toEqual({
      createdAt: 1,
      nested: { cacheHitTokens: 2 },
      NewInbox: { inboxId: 3 },
    })
  })

  it('对已经归一化的 camelCase 对象幂等', () => {
    const input = { createdAt: 1, nested: [{ cacheHitTokens: 2 }] }
    expect(fromWire(input)).toEqual(input)
  })

  it('保留 provider endpoints 的 Format 键名', () => {
    const provider = parseProvider({
      id: 'p',
      name: 'Provider',
      models: [],
      endpoints: { OpenAIChatCompletions: 'https://example.test/v1' },
      provider_tag: 'DeepSeek',
    }) as Provider
    expect(provider.providerTag).toBe('DeepSeek')
    expect(provider.endpoints?.OpenAIChatCompletions).toBe(
      'https://example.test/v1',
    )
  })
})

describe('DTO 运行时解析（真实后端 snake_case wire JSON）', () => {
  it('解析 Agent 的全部字段', () => {
    const agent = parseAgent({
      id: 'agent-1',
      parent_id: null,
      name: 'Agent',
      cwd: 'C:\\work',
      auto_mode: true,
      provider_id: 'provider-1',
      model_id: 'model-1',
      format: 'OpenAIChatCompletions',
      preset: 'Medium',
      network_parameter: {
        connection_timeout: 30_000,
        streaming_first_token_timeout: 180_000,
        streaming_sse_timeout: 30_000,
        non_streaming_response_timeout: 120_000,
      },
      network_error_retry: 3,
      server_error_retry: 2,
      malformed_output_retry: 1,
      context_size: 100,
      latest_tps: 42,
      latest_cache_hit_rate: 0.75,
      cache_heartbeat_interval: 5,
      cache_heartbeat_minimal_context: 1000,
      last_inference_request_time: 10,
      last_cache_heartbeat_time: null,
      max_cache_heartbeat_time: null,
      initial_tools: [
        {
          name: 'read_text',
          description: 'read',
          parameters_schema: { type: 'object' },
        },
      ],
      actor_running: true,
      archived: false,
      actor_state: 'Running',
      error: null,
      created_at: 123,
    }) as Agent

    expect(agent.parentId).toBeNull()
    expect(agent.autoMode).toBe(true)
    expect(agent.networkParameter.connectionTimeout).toBe(30_000)
    expect(agent.latestCacheHitRate).toBe(0.75)
    expect(agent.lastCacheHeartbeatTime).toBeNull()
    expect(agent.initialTools[0]?.parametersSchema).toEqual({ type: 'object' })
    expect(agent.actorState).toBe('Running')
    expect(agent.createdAt).toBe(123)
  })

  it('解析 AgentSnapshot，包括 asyncToolCalls 与交互', () => {
    const snapshot = parseAgentSnapshot({
      message: [
        {
          id: 1,
          agent_id: 'a',
          message_type: 'User',
          text: 'hi',
          tool_call_id: null,
          tool_name: null,
          tool_arguments: null,
          async_tool_execution_id: null,
          created_at: 100,
          medias: [
            {
              id: 'm1',
              message_id: 1,
              position: 0,
              mime: 'image/png',
              size: 42,
              has_preview: true,
            },
          ],
        },
      ],
      inbox: [
        {
          id: 2,
          agent_id: 'a',
          cut_in: true,
          message_type: 'User',
          text: 'queued',
          async_tool_execution_id: null,
          created_at: 101,
          medias: [],
        },
      ],
      asyncToolCalls: [
        {
          async_tool_execution_id: 'exec-1',
          tool_execution_id: 'tool-1',
          agent_id: 'a',
          call_message_id: 3,
          tool_name: 'shell',
          tool_parameter: '{}',
        },
      ],
      interactions: [
        {
          interaction_id: 7,
          interaction: { Approval: { message: 'run shell' } },
        },
      ],
    })

    expect(snapshot.message[0]?.cutIn).toBe(false)
    expect(snapshot.message[0]?.medias[0]?.hasPreview).toBe(true)
    expect(snapshot.inbox[0]?.cutIn).toBe(true)
    expect(snapshot.asyncToolCalls[0]?.asyncToolExecutionId).toBe('exec-1')
    expect(snapshot.interactions[0]?.interaction).toEqual({
      Approval: { message: 'run shell' },
    })
  })

  it('解析虚拟根与盘符根目录列表', () => {
    const virtualRoot = parseDirectoryListing({
      current_path: null,
      parent_path: null,
      can_go_up: false,
      directories: [
        { name: 'C:\\', path: 'C:\\' },
        { name: 'D:\\', path: 'D:\\' },
      ],
      files: [],
    })
    expect(virtualRoot.currentPath).toBeNull()
    expect(virtualRoot.canGoUp).toBe(false)
    expect(virtualRoot.directories[0]?.name).toBe('C:\\')

    const driveRoot = parseDirectoryListing({
      current_path: 'C:\\',
      parent_path: null,
      can_go_up: true,
      directories: [],
      files: [{ name: 'readme.txt', path: 'C:\\readme.txt' }],
    })
    expect(driveRoot.canGoUp).toBe(true)
    expect(driveRoot.files[0]?.name).toBe('readme.txt')
  })

  it('解析用量统计分页', () => {
    const page = parseUsageStatisticsPage({
      rows: [
        {
          id: 1,
          created_at: 10,
          provider_id: 'p',
          model_id: 'm',
          prompt_tokens: 100,
          cache_hit_tokens: 80,
          cache_miss_tokens: 20,
          completion_tokens: 30,
          reasoning_tokens: 10,
          output_tokens: 20,
        },
      ],
      summary: {
        request_count: 1,
        prompt_tokens: 100,
        cache_hit_tokens: 80,
        cache_miss_tokens: 20,
        completion_tokens: 30,
        reasoning_tokens: 10,
        output_tokens: 20,
      },
      total: 1,
      page: 2,
      page_size: 50,
    })

    expect(page.rows[0]?.cacheHitTokens).toBe(80)
    expect(page.summary.requestCount).toBe(1)
    expect(page.pageSize).toBe(50)
  })
})

describe('事件解析（externally-tagged）', () => {
  it('解析 unit variant 与嵌套 ModelDelta', () => {
    expect(parseAgentEvent('FinalOutput')).toBe('FinalOutput')

    const event = parseAgentEvent({
      ModelDelta: { delta: { Output: { text: 'hello' } } },
    })
    if (typeof event === 'string' || !('ModelDelta' in event)) {
      throw new Error('unexpected event')
    }
    const delta = event.ModelDelta.delta as ModelDelta
    expect(delta).toEqual({ Output: { text: 'hello' } })

    const finish = parseAgentEvent({
      ModelDelta: { delta: { Finish: 'Stop' } },
    })
    if (typeof finish === 'string' || !('ModelDelta' in finish)) {
      throw new Error('unexpected event')
    }
    expect(finish.ModelDelta.delta).toEqual({ Finish: 'Stop' })
  })

  it('解析交互事件', () => {
    const event = parseAgentEvent({
      NewInteraction: {
        interaction: {
          interaction_id: 7,
          interaction: { Approval: { message: 'run shell' } },
        },
      },
    })
    if (typeof event === 'string' || !('NewInteraction' in event)) {
      throw new Error('unexpected event')
    }
    expect(event.NewInteraction.interaction.interactionId).toBe(7)
    expect(event.NewInteraction.interaction.interaction).toEqual({
      Approval: { message: 'run shell' },
    })

    const question = parseAgentEvent({
      NewInteraction: {
        interaction: {
          interaction_id: 8,
          interaction: {
            Question: {
              questions: [
                {
                  brief: '语言？',
                  detail: null,
                  options: [{ brief: 'Rust', detail: null }],
                  multiple: false,
                },
              ],
            },
          },
        },
      },
    })
    if (typeof question === 'string' || !('NewInteraction' in question)) {
      throw new Error('unexpected event')
    }
    expect(question.NewInteraction.interaction.interaction).toEqual({
      Question: {
        questions: [
          {
            brief: '语言？',
            detail: null,
            options: [{ brief: 'Rust', detail: null }],
            multiple: false,
          },
        ],
      },
    })
  })

  it('解析服务器事件', () => {
    const event = parseServerEvent({
      AgentDelete: { agent_id: 'agent-1' },
    })
    expect(event).toEqual({ AgentDelete: { agentId: 'agent-1' } })
  })

  it('拒绝未知事件变体', () => {
    expect(() => parseAgentEvent({ Unknown: {} })).toThrow(ContractError)
    expect(() => parseServerEvent('NoSuchEvent')).toThrow(ContractError)
  })
})
