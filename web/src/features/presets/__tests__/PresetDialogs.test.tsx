import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'

import {
  deletePreset,
  listPresets,
  listProviders,
  upsertPreset,
} from '@/lib/api'
import type { AgentPreset, Provider } from '@/types/contract'

import { PresetFormDialog } from '../PresetFormDialog'
import { PresetListDialog } from '../PresetListDialog'

vi.mock('@/lib/api', () => ({
  listPresets: vi.fn(),
  listProviders: vi.fn(),
  upsertPreset: vi.fn(),
  deletePreset: vi.fn(),
}))

const mockedListPresets = vi.mocked(listPresets)
const mockedListProviders = vi.mocked(listProviders)
const mockedUpsertPreset = vi.mocked(upsertPreset)
const mockedDeletePreset = vi.mocked(deletePreset)

const providers: Provider[] = [
  {
    id: 'provider-a',
    name: 'Provider A',
    models: [
      {
        id: 'model-a1',
        name: 'Model A1',
        formats: ['OpenAIChatCompletions'],
        presets: ['Off', 'Medium'],
        inputModalities: ['Text'],
        outputModalities: ['Text'],
        contextLimit: 128_000,
      },
    ],
  },
  {
    id: 'provider-b',
    name: 'Provider B',
    models: [
      {
        id: 'model-b1',
        name: 'Model B1',
        formats: ['OpenAIChatCompletions'],
        presets: ['Low'],
        inputModalities: ['Text'],
        outputModalities: ['Text'],
        contextLimit: 64_000,
      },
    ],
  },
]

const preset: AgentPreset = {
  name: '代码审查',
  description: '用于审查改动',
  providerId: 'provider-a',
  modelId: 'model-a1',
  format: 'OpenAIChatCompletions',
  preset: 'Medium',
  networkParameter: {
    connectionTimeout: 10_000,
    streamingFirstTokenTimeout: 20_000,
    streamingSseTimeout: 30_000,
    nonStreamingResponseTimeout: 40_000,
  },
  networkErrorRetry: -1,
  serverErrorRetry: 2,
  malformedOutputRetry: 0,
  cacheHeartbeatInterval: 15,
  cacheHeartbeatMinimalContext: 1_024,
}

beforeEach(() => {
  mockedListPresets.mockReset()
  mockedListProviders.mockReset()
  mockedUpsertPreset.mockReset()
  mockedDeletePreset.mockReset()
  mockedListPresets.mockResolvedValue([preset])
  mockedListProviders.mockResolvedValue(providers)
})

describe('PresetListDialog', () => {
  it('renders the list with provider, model and heartbeat summary', async () => {
    render(<PresetListDialog open onOpenChange={vi.fn()} />)

    expect(await screen.findByText('代码审查')).toBeInTheDocument()
    expect(screen.getByText('用于审查改动')).toBeInTheDocument()
    expect(screen.getByText('Provider A · model-a1')).toBeInTheDocument()
    expect(
      screen.getByText('每 15 分钟保活（最少 1024 tokens）'),
    ).toBeInTheDocument()
  })

  it('shows the empty state with a create shortcut', async () => {
    mockedListPresets.mockResolvedValue([])
    render(<PresetListDialog open onOpenChange={vi.fn()} />)
    expect(await screen.findByText('还没有预设')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '新建预设' })).toBeInTheDocument()
  })

  it('shows a loading error and retries', async () => {
    mockedListPresets.mockRejectedValueOnce(new Error('预设数据库不可用'))
    mockedListPresets.mockResolvedValueOnce([preset])
    render(<PresetListDialog open onOpenChange={vi.fn()} />)

    expect(await screen.findByText('预设数据库不可用')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '重试' }))
    expect(await screen.findByText('代码审查')).toBeInTheDocument()
  })

  it('deletes only after inline confirmation', async () => {
    mockedDeletePreset.mockResolvedValue(preset)
    render(<PresetListDialog open onOpenChange={vi.fn()} />)
    await screen.findByText('代码审查')

    fireEvent.click(screen.getByRole('button', { name: '删除' }))
    expect(mockedDeletePreset).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: '确认删除' }))

    await waitFor(() =>
      expect(mockedDeletePreset).toHaveBeenCalledExactlyOnceWith('代码审查'),
    )
    await waitFor(() =>
      expect(screen.queryByText('代码审查')).not.toBeInTheDocument(),
    )
  })

  it('opens the form in edit mode', async () => {
    render(<PresetListDialog open onOpenChange={vi.fn()} />)
    await screen.findByText('代码审查')

    fireEvent.click(screen.getByRole('button', { name: '编辑' }))
    expect(screen.getByLabelText('预设名称')).toHaveValue('代码审查')
    expect(screen.getByLabelText('预设名称')).toBeDisabled()
  })
})

describe('PresetFormDialog', () => {
  it('requires a name and API key when creating', async () => {
    render(
      <PresetFormDialog
        open
        onOpenChange={vi.fn()}
        providers={providers}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: '创建预设' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '预设名称不能为空',
    )
    expect(mockedUpsertPreset).not.toHaveBeenCalled()

    fireEvent.change(screen.getByLabelText('预设名称'), {
      target: { value: '新预设' },
    })
    fireEvent.click(screen.getByRole('button', { name: '创建预设' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '新建预设必须填写 API Key',
    )
  })

  it('creates with parsed provider configuration and reports the saved preset', async () => {
    mockedUpsertPreset.mockResolvedValue(preset)
    const onSaved = vi.fn()
    const onOpenChange = vi.fn()
    render(
      <PresetFormDialog
        open
        onOpenChange={onOpenChange}
        providers={providers}
        onSaved={onSaved}
      />,
    )

    await waitFor(() =>
      expect(screen.getByLabelText('Provider')).toHaveValue('provider-a'),
    )
    fireEvent.change(screen.getByLabelText('预设名称'), {
      target: { value: '  新预设  ' },
    })
    fireEvent.change(screen.getByLabelText('API Key'), {
      target: { value: 'sk-test' },
    })
    fireEvent.click(screen.getByRole('button', { name: '创建预设' }))

    await waitFor(() =>
      expect(mockedUpsertPreset).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({
          name: '新预设',
          providerId: 'provider-a',
          modelId: 'model-a1',
          key: 'sk-test',
          networkParameter: {
            connectionTimeout: 30_000,
            streamingFirstTokenTimeout: 180_000,
            streamingSseTimeout: 30_000,
            nonStreamingResponseTimeout: 120_000,
          },
          networkErrorRetry: 0,
          serverErrorRetry: 0,
          malformedOutputRetry: 0,
          cacheHeartbeatInterval: 0,
          cacheHeartbeatMinimalContext: 0,
        }),
      ),
    )
    expect(onSaved).toHaveBeenCalledExactlyOnceWith(preset)
    expect(onOpenChange).toHaveBeenCalledExactlyOnceWith(false)
  })

  it('keeps the existing key when editing with an empty key field', async () => {
    mockedUpsertPreset.mockResolvedValue(preset)
    render(
      <PresetFormDialog
        open
        onOpenChange={vi.fn()}
        preset={preset}
        providers={providers}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: '保存修改' }))
    await waitFor(() =>
      expect(mockedUpsertPreset).toHaveBeenCalledWith(
        expect.objectContaining({ key: null, name: '代码审查' }),
      ),
    )
  })

  it('keeps the draft and shows the server error when saving fails', async () => {
    mockedUpsertPreset.mockRejectedValue(new Error('API Key 无效'))
    const onOpenChange = vi.fn()
    render(
      <PresetFormDialog
        open
        onOpenChange={onOpenChange}
        preset={preset}
        providers={providers}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: '保存修改' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('API Key 无效')
    expect(screen.getByLabelText('预设名称')).toHaveValue('代码审查')
    expect(onOpenChange).not.toHaveBeenCalled()
  })

  it('links provider, model, format and reasoning preset', async () => {
    render(
      <PresetFormDialog
        open
        onOpenChange={vi.fn()}
        providers={providers}
      />,
    )
    await waitFor(() =>
      expect(screen.getByLabelText('Provider')).toHaveValue('provider-a'),
    )
    fireEvent.change(screen.getByLabelText('Provider'), {
      target: { value: 'provider-b' },
    })
    expect(screen.getByLabelText('模型')).toHaveValue('model-b1')
    expect(screen.getByLabelText('推理强度')).toHaveValue('Low')
    expect(screen.getByLabelText('接口格式')).toHaveValue(
      'OpenAIChatCompletions',
    )
  })
})
