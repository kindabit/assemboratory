import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, screen, waitFor } from '@testing-library/react'

import type { WorkspaceStoreDependencies } from '@/app/store'
import { configAgent } from '@/lib/api'
import { createFakeWorkspace, makeAgent, renderMobilePage, type FakeWorkspace } from '@/test/mobile'
import type { Model, Provider } from '@/types/contract'

import AgentConfigPage from './AgentConfigPage'

const { injected } = vi.hoisted(() => ({ injected: { current: null as WorkspaceStoreDependencies | null } }))

vi.mock('@/app/store', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/app/store')>()),
  createDefaultWorkspaceDependencies: () => injected.current,
}))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  configAgent: vi.fn(),
}))

const mockedConfigAgent = vi.mocked(configAgent)

function model(id: string, name: string, presets: Model['presets']): Model {
  return { id, name, formats: ['OpenAIChatCompletions'], presets, inputModalities: ['Text'], outputModalities: ['Text'], contextLimit: 0 }
}

const providers: Provider[] = [
  { id: 'p1', name: 'Provider One', models: [model('m1', 'Model One', ['Off', 'Medium']), model('m2', 'Model Two', ['High'])] },
  { id: 'p2', name: 'Provider Two', models: [model('m3', 'Model Three', ['Off'])] },
]

let workspace: FakeWorkspace

async function renderConfig() {
  const result = renderMobilePage(<AgentConfigPage agentId="agent-1" />)
  await waitFor(() => expect(workspace.serverEvents.connections).toHaveLength(1))
  workspace.serverEvents.connections[0].resolveReady()
  await screen.findByRole('button', { name: '保存配置' })
  return result
}

beforeEach(() => {
  window.history.replaceState(null, '', '/mobile/agents/agent-1/config')
  mockedConfigAgent.mockReset()
  workspace = createFakeWorkspace({
    providers,
    agents: [
      makeAgent({
        id: 'agent-1',
        name: '代码审查',
        providerId: 'p1',
        modelId: 'm1',
        preset: 'Off',
        networkParameter: { connectionTimeout: 30000, streamingFirstTokenTimeout: 180000, streamingSseTimeout: 30000, nonStreamingResponseTimeout: 120000 },
        networkErrorRetry: 0,
        serverErrorRetry: 2,
        malformedOutputRetry: 0,
        cacheHeartbeatInterval: 5,
        cacheHeartbeatMinimalContext: 1000,
      }),
    ],
  })
  injected.current = workspace.dependencies
})

describe('AgentConfigPage', () => {
  it('shows the current configuration of the agent', async () => {
    await renderConfig()

    expect(screen.getByRole('button', { name: 'Provider Provider One' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '模型 Model One' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '推理强度 关闭推理' })).toBeInTheDocument()
    expect(screen.getByLabelText('连接')).toHaveValue(30000)
    expect(screen.getByLabelText('服务端错误（API Key 错误除外）')).toHaveValue(2)
    expect(screen.getByLabelText('心跳间隔（分钟，0 关闭）')).toHaveValue(5)
    expect(screen.getByRole('checkbox')).not.toBeChecked()
  })

  it('saves the selected model and the edited fields', async () => {
    const saved = makeAgent({ id: 'agent-1', modelId: 'm2' })
    mockedConfigAgent.mockResolvedValue(saved)
    await renderConfig()

    fireEvent.click(screen.getByRole('button', { name: '模型 Model One' }))
    fireEvent.click(await screen.findByRole('radio', { name: /Model Two/ }))
    // Model Two 只支持 High：切换模型后推理强度自动落到支持的第一项。
    expect(screen.getByRole('button', { name: '推理强度 高' })).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('连接'), { target: { value: '15000' } })
    fireEvent.click(screen.getByRole('button', { name: '网络错误：无限重试' }))
    fireEvent.click(screen.getByRole('checkbox'))
    fireEvent.click(screen.getByRole('button', { name: '保存配置' }))

    await waitFor(() => {
      expect(mockedConfigAgent).toHaveBeenCalledExactlyOnceWith('agent-1', {
        providerId: 'p1',
        modelId: 'm2',
        format: 'OpenAIChatCompletions',
        preset: 'High',
        networkParameter: { connectionTimeout: 15000, streamingFirstTokenTimeout: 180000, streamingSseTimeout: 30000, nonStreamingResponseTimeout: 120000 },
        networkErrorRetry: -1,
        serverErrorRetry: 2,
        malformedOutputRetry: 0,
        cacheHeartbeatInterval: 5,
        cacheHeartbeatMinimalContext: 1000,
        key: null,
        autoMode: true,
      })
    })
    await waitFor(() => expect(window.location.pathname).toBe('/mobile/agents/agent-1'))
  })

  it('shows field errors and does not submit an invalid draft', async () => {
    await renderConfig()

    fireEvent.change(screen.getByLabelText('连接'), { target: { value: '' } })
    fireEvent.click(screen.getByRole('button', { name: '保存配置' }))

    expect(await screen.findByText('不能为空')).toBeInTheDocument()
    expect(mockedConfigAgent).not.toHaveBeenCalled()
  })

  it('keeps the draft and shows the error when saving fails', async () => {
    mockedConfigAgent.mockRejectedValue(new Error('模型不可用'))
    await renderConfig()

    fireEvent.change(screen.getByLabelText('连接'), { target: { value: '15000' } })
    fireEvent.click(screen.getByRole('button', { name: '保存配置' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('模型不可用')
    expect(screen.getByLabelText('连接')).toHaveValue(15000)
  })

  it('locks the form while the agent is running', async () => {
    workspace = createFakeWorkspace({ providers, agents: [makeAgent({ id: 'agent-1', providerId: 'p1', modelId: 'm1', preset: 'Off', actorState: 'Running', actorRunning: true })] })
    injected.current = workspace.dependencies
    await renderConfig()

    expect(screen.getByText('运行中或已归档的 Agent 不能修改配置。')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '保存配置' })).toBeDisabled()
    expect(screen.getByLabelText('连接')).toBeDisabled()
  })
})
