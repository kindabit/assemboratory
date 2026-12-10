import { useState } from 'react'
import { CalendarRange, RefreshCw, Search } from 'lucide-react'

import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, Field, NativeSelect, Notice, Spinner, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui'
import { listProviders, queryUsageStatistics } from '@/lib/api'
import { useAsyncResource } from '@/lib/useAsyncResource'
import { cn } from '@/lib/utils'
import type { Provider, UsageStatisticsPage, UsageStatisticsRecord, UsageStatisticsSummary } from '@/types/contract'

import { buildUsageQuery, clampPage, DEFAULT_USAGE_FILTERS, EMPTY_USAGE_SUMMARY, formatOptionalTokens, formatUsageTimestamp, pageCount, USAGE_PAGE_SIZE, USAGE_RANGE_OPTIONS, usageSummaryCards, type UsageFilters, type UsageRange } from './usageStatistics'

export interface UsageDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /**
   * 已加载的 Provider 元数据。省略时对话框打开后自行调用 `listProviders()`；
   * 用量查询本身不依赖 Provider 列表，加载失败只会影响筛选下拉框。
   */
  providers?: readonly Provider[]
}

export function UsageDialog({ open, onOpenChange, providers: providersProp }: UsageDialogProps) {
  const [draft, setDraft] = useState<UsageFilters>({ ...DEFAULT_USAGE_FILTERS })
  const [applied, setApplied] = useState<UsageFilters>({ ...DEFAULT_USAGE_FILTERS })
  const [page, setPage] = useState(1)
  // 每次点击“查询”都重新请求，即使筛选条件没有变化。
  const [queryToken, setQueryToken] = useState(0)

  const { data: loadedProviders, error: providersError } = useAsyncResource(listProviders, 'providers', {
    enabled: open && providersProp === undefined,
    resetWhenDisabled: false,
  })
  const providers = providersProp ?? loadedProviders ?? []

  const queryKey = `${queryToken}|${applied.range}|${applied.providerId}|${applied.modelId}|${page}`
  const { data, error, loading, reload } = useAsyncResource<UsageStatisticsPage>(() => queryUsageStatistics(buildUsageQuery(applied, page, Date.now())), queryKey, {
    enabled: open,
    resetWhenDisabled: false,
  })

  const selectedProvider = providers.find((provider) => provider.id === draft.providerId)
  const modelOptions = selectedProvider?.models ?? []
  const summary: Readonly<UsageStatisticsSummary> = data?.summary ?? EMPTY_USAGE_SUMMARY
  const summaryCards = usageSummaryCards(summary)
  const totalPages = pageCount(data?.total ?? 0, data?.pageSize ?? USAGE_PAGE_SIZE)
  const currentPage = data?.page ?? page
  const isInitialLoading = loading && data === null
  const isEmpty = !loading && error === null && data !== null && data.rows.length === 0

  const providerName = (id: string) => providers.find((provider) => provider.id === id)?.name ?? id

  function handleApply() {
    setApplied({ ...draft })
    setPage(1)
    setQueryToken((token) => token + 1)
  }

  function handleRange(range: UsageRange) {
    setDraft((previous) => ({ ...previous, range }))
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[calc(100dvh-1rem)] max-w-6xl">
        <DialogHeader>
          <DialogTitle>用量统计</DialogTitle>
          <DialogDescription>按时间、Provider 与模型查询已完成请求的 token 用量；汇总覆盖当前筛选的全部结果。</DialogDescription>
        </DialogHeader>

        <DialogBody className="grid gap-4">
          <form
            className="grid gap-4 rounded-lg border bg-muted/20 p-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,0.7fr)_minmax(0,0.7fr)_auto] lg:items-end"
            onSubmit={(event) => {
              event.preventDefault()
              handleApply()
            }}
          >
            <div className="grid gap-2">
              <span className="text-sm font-medium">时间范围</span>
              <div className="flex flex-wrap gap-1.5" role="group" aria-label="时间范围">
                {USAGE_RANGE_OPTIONS.map((option) => (
                  <Button key={option.value} type="button" size="sm" variant={draft.range === option.value ? 'default' : 'outline'} aria-pressed={draft.range === option.value} title={option.description} onClick={() => handleRange(option.value)}>
                    {option.label}
                  </Button>
                ))}
                <span className="flex items-center gap-1 text-xs text-muted-foreground">
                  <CalendarRange className="size-3.5" />
                  {draft.range === 'all' ? '不限起始时间' : '含结束时间'}
                </span>
              </div>
            </div>

            <Field label="Provider">
              {({ id }) => (
                <NativeSelect
                  id={id}
                  value={draft.providerId}
                  onChange={(event) => {
                    const providerId = event.target.value
                    setDraft((previous) => ({ ...previous, providerId, modelId: '' }))
                  }}
                >
                  <option value="">全部 Provider</option>
                  {providers.map((provider) => (
                    <option key={provider.id} value={provider.id}>
                      {provider.name}
                    </option>
                  ))}
                </NativeSelect>
              )}
            </Field>

            <Field label="模型">
              {({ id }) => (
                <NativeSelect id={id} value={draft.modelId} disabled={selectedProvider === undefined} onChange={(event) => setDraft((previous) => ({ ...previous, modelId: event.target.value }))}>
                  <option value="">全部模型</option>
                  {modelOptions.map((model) => (
                    <option key={model.id} value={model.id}>
                      {model.name}
                    </option>
                  ))}
                </NativeSelect>
              )}
            </Field>

            <Button type="submit" disabled={loading} className="lg:mb-px">
              {loading ? <Spinner /> : <Search />}
              {loading ? '查询中…' : '查询'}
            </Button>
          </form>

          {providersError !== null ? <Notice tone="warning">Provider 列表加载失败：{providersError}。仍可按时间范围查询。</Notice> : null}

          <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-4">
            {summaryCards.map((card) => (
              <Card key={card.label} className="gap-1 py-3">
                <CardHeader className="px-4 py-0">
                  <CardTitle className="text-xs font-medium text-muted-foreground">{card.label}</CardTitle>
                </CardHeader>
                <CardContent className="px-4 py-0">
                  <p className="text-xl font-semibold tabular-nums">{card.value}</p>
                </CardContent>
              </Card>
            ))}
          </div>

          {isInitialLoading ? (
            <div role="status" className="flex items-center gap-2 rounded-lg border bg-muted/30 px-4 py-8 text-sm text-muted-foreground">
              <Spinner />
              正在读取用量统计…
            </div>
          ) : error !== null ? (
            <Notice
              action={
                <Button type="button" size="sm" variant="outline" onClick={reload}>
                  <RefreshCw />
                  重试
                </Button>
              }
            >
              {error}
            </Notice>
          ) : isEmpty ? (
            <div className="rounded-lg border border-dashed px-6 py-12 text-center">
              <p className="text-sm font-medium">所选范围内没有用量记录</p>
              <p className="mt-1 text-xs text-muted-foreground">尝试放宽时间范围，或清除 Provider / 模型筛选。</p>
            </div>
          ) : data !== null ? (
            <div className={cn('overflow-hidden rounded-lg border transition-opacity', loading && 'opacity-60')} aria-busy={loading}>
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead className="whitespace-nowrap">时间</TableHead>
                    <TableHead>Provider</TableHead>
                    <TableHead>模型</TableHead>
                    <TableHead className="text-right">Prompt</TableHead>
                    <TableHead className="text-right">缓存命中</TableHead>
                    <TableHead className="text-right">缓存未命中</TableHead>
                    <TableHead className="text-right">Completion</TableHead>
                    <TableHead className="text-right">思维链</TableHead>
                    <TableHead className="text-right">输出</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {data.rows.map((row) => (
                    <UsageRow key={row.id} row={row} providerName={providerName(row.providerId)} />
                  ))}
                </TableBody>
              </Table>
            </div>
          ) : null}

          {data !== null && data.total > 0 ? (
            <div className="flex flex-wrap items-center justify-between gap-3">
              <Badge variant="secondary" className="font-normal">
                共 {data.total.toLocaleString('zh-CN')} 条 · 每页 {USAGE_PAGE_SIZE} 条
              </Badge>
              <div className="flex items-center gap-2">
                <Button type="button" size="sm" variant="outline" disabled={loading || currentPage <= 1} onClick={() => setPage((previous) => clampPage(previous - 1, data.total, data.pageSize))}>
                  上一页
                </Button>
                <span className="min-w-28 text-center text-xs text-muted-foreground tabular-nums">
                  第 {currentPage} / {totalPages} 页
                </span>
                <Button type="button" size="sm" variant="outline" disabled={loading || currentPage >= totalPages} onClick={() => setPage((previous) => clampPage(previous + 1, data.total, data.pageSize))}>
                  下一页
                </Button>
              </div>
            </div>
          ) : null}
        </DialogBody>

        <DialogFooter>
          <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
            关闭
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function UsageRow({ row, providerName }: { row: UsageStatisticsRecord; providerName: string }) {
  return (
    <TableRow>
      <TableCell className="whitespace-nowrap text-muted-foreground">{formatUsageTimestamp(row.createdAt)}</TableCell>
      <TableCell title={row.providerId}>{providerName}</TableCell>
      <TableCell className="max-w-56 truncate" title={row.modelId}>
        {row.modelId}
      </TableCell>
      <TableCell className="text-right tabular-nums">{formatOptionalTokens(row.promptTokens)}</TableCell>
      <TableCell className="text-right tabular-nums">{formatOptionalTokens(row.cacheHitTokens)}</TableCell>
      <TableCell className="text-right tabular-nums">{formatOptionalTokens(row.cacheMissTokens)}</TableCell>
      <TableCell className="text-right tabular-nums">{formatOptionalTokens(row.completionTokens)}</TableCell>
      <TableCell className="text-right tabular-nums">{formatOptionalTokens(row.reasoningTokens)}</TableCell>
      <TableCell className="text-right tabular-nums">{formatOptionalTokens(row.outputTokens)}</TableCell>
    </TableRow>
  )
}
