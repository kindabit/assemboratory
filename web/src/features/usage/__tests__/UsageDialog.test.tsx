import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'

import { listProviders, queryUsageStatistics } from '@/lib/api'
import type {
  Provider,
  UsageStatisticsPage,
  UsageStatisticsQuery,
} from '@/types/contract'

import { UsageDialog } from '../UsageDialog'
import { DAY_MILLISECONDS } from '../usageStatistics'

vi.mock('@/lib/api', () => ({
  listProviders: vi.fn(),
  queryUsageStatistics: vi.fn(),
}))

const mockedListProviders = vi.mocked(listProviders)
const mockedQuery = vi.mocked(queryUsageStatistics)

const providers: Provider[] = [
  {
    id: 'provider-a',
    name: 'Provider A',
    models: [
      {
        id: 'model-a1',
        name: 'Model A1',
        formats: ['OpenAIChatCompletions'],
        presets: ['Medium'],
        inputModalities: ['Text'],
        outputModalities: ['Text'],
        contextLimit: 128_000,
      },
    ],
  },
]

function page(overrides: Partial<UsageStatisticsPage> = {}): UsageStatisticsPage {
  return {
    rows: [
      {
        id: 1,
        createdAt: 1_700_000_000_000,
        providerId: 'provider-a',
        modelId: 'model-a1',
        promptTokens: 100,
        cacheHitTokens: 80,
        cacheMissTokens: 20,
        completionTokens: 50,
        reasoningTokens: 10,
        outputTokens: 40,
      },
    ],
    summary: {
      requestCount: 1,
      promptTokens: 100,
      cacheHitTokens: 80,
      cacheMissTokens: 20,
      completionTokens: 50,
      reasoningTokens: 10,
      outputTokens: 40,
    },
    total: 1,
    page: 1,
    pageSize: 50,
    ...overrides,
  }
}

function renderDialog() {
  const onOpenChange = vi.fn()
  const result = render(
    <UsageDialog open onOpenChange={onOpenChange} providers={providers} />,
  )
  return { ...result, onOpenChange }
}

beforeEach(() => {
  mockedListProviders.mockReset()
  mockedQuery.mockReset()
  mockedListProviders.mockResolvedValue(providers)
})

describe('UsageDialog', () => {
  it('loads page one and renders summary and rows', async () => {
    mockedQuery.mockResolvedValue(page())
    renderDialog()

    expect(await screen.findByText('model-a1')).toBeInTheDocument()
    expect(screen.getByText('缓存命中率')).toBeInTheDocument()
    expect(screen.getByText('80.0%')).toBeInTheDocument()
    expect(mockedQuery).toHaveBeenCalledWith({
      startTime: expect.any(Number),
      endTime: expect.any(Number),
      providerId: null,
      modelId: null,
      page: 1,
      pageSize: 50,
    })
    const query = mockedQuery.mock.calls[0][0]
    expect(query.endTime! - query.startTime!).toBe(30 * DAY_MILLISECONDS)
  })

  it('applies the range and provider filters on submit', async () => {
    mockedQuery.mockResolvedValue(page())
    renderDialog()
    await screen.findByText('model-a1')

    fireEvent.click(screen.getByRole('button', { name: '近 7 天' }))
    fireEvent.change(screen.getByLabelText('Provider'), {
      target: { value: 'provider-a' },
    })
    fireEvent.change(screen.getByLabelText('模型'), {
      target: { value: 'model-a1' },
    })
    fireEvent.click(screen.getByRole('button', { name: '查询' }))

    await waitFor(() => expect(mockedQuery).toHaveBeenCalledTimes(2))
    const query = mockedQuery.mock.calls[1][0]
    expect(query.providerId).toBe('provider-a')
    expect(query.modelId).toBe('model-a1')
    expect(query.endTime! - query.startTime!).toBe(7 * DAY_MILLISECONDS)
  })

  it('paginates in 50-row pages', async () => {
    mockedQuery.mockImplementation(async (query: UsageStatisticsQuery) =>
      page({
        total: 120,
        page: query.page,
        rows: query.page === 1 ? page().rows : [],
      }),
    )
    renderDialog()
    await screen.findByText('model-a1')
    expect(screen.getByText('第 1 / 3 页')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: '下一页' }))
    await waitFor(() =>
      expect(mockedQuery).toHaveBeenLastCalledWith(
        expect.objectContaining({ page: 2, pageSize: 50 }),
      ),
    )
    expect(await screen.findByText('第 2 / 3 页')).toBeInTheDocument()
  })

  it('shows an empty state for an empty result', async () => {
    mockedQuery.mockResolvedValue(
      page({
        rows: [],
        summary: {
          requestCount: 0,
          promptTokens: 0,
          cacheHitTokens: 0,
          cacheMissTokens: 0,
          completionTokens: 0,
          reasoningTokens: 0,
          outputTokens: 0,
        },
        total: 0,
      }),
    )
    renderDialog()
    expect(
      await screen.findByText('所选范围内没有用量记录'),
    ).toBeInTheDocument()
  })

  it('shows the error and retries the current query', async () => {
    mockedQuery.mockRejectedValueOnce(new Error('数据库不可用'))
    mockedQuery.mockResolvedValueOnce(page())
    renderDialog()

    expect(await screen.findByRole('alert')).toHaveTextContent('数据库不可用')
    fireEvent.click(screen.getByRole('button', { name: '重试' }))
    expect(await screen.findByText('model-a1')).toBeInTheDocument()
    expect(mockedQuery).toHaveBeenCalledTimes(2)
  })
})
