import { describe, expect, it } from 'vitest'

import {
  DAY_MILLISECONDS,
  DEFAULT_USAGE_FILTERS,
  EMPTY_USAGE_SUMMARY,
  USAGE_PAGE_SIZE,
  buildUsageQuery,
  clampPage,
  formatOptionalTokens,
  formatUsageTimestamp,
  pageCount,
  usageRangeLabel,
  usageRangeStart,
  usageSummaryCards,
} from '../usageStatistics'

describe('usage pagination', () => {
  it('uses 50 rows per page', () => {
    expect(USAGE_PAGE_SIZE).toBe(50)
  })

  it('handles empty, partial and large totals', () => {
    expect(pageCount(0)).toBe(1)
    expect(pageCount(1)).toBe(1)
    expect(pageCount(50)).toBe(1)
    expect(pageCount(51)).toBe(2)
    expect(pageCount(101)).toBe(3)
    expect(pageCount(10, 0)).toBe(1)
  })

  it('clamps page numbers into the valid range', () => {
    expect(clampPage(0, 0)).toBe(1)
    expect(clampPage(-3, 100)).toBe(1)
    expect(clampPage(2, 100)).toBe(2)
    expect(clampPage(99, 100)).toBe(2)
    expect(clampPage(Number.NaN, 100)).toBe(1)
  })
})

describe('usage ranges', () => {
  const now = 1_700_000_000_000

  it('computes inclusive start times', () => {
    expect(usageRangeStart('7d', now)).toBe(now - 7 * DAY_MILLISECONDS)
    expect(usageRangeStart('30d', now)).toBe(now - 30 * DAY_MILLISECONDS)
    expect(usageRangeStart('all', now)).toBeNull()
  })

  it('labels every range', () => {
    expect(usageRangeLabel('7d')).toBe('近 7 天')
    expect(usageRangeLabel('30d')).toBe('近 30 天')
    expect(usageRangeLabel('all')).toBe('全部')
  })

  it('builds the backend query with camelCase contract fields', () => {
    expect(
      buildUsageQuery(
        { range: '7d', providerId: 'provider-a', modelId: 'model-a' },
        3,
        now,
      ),
    ).toEqual({
      startTime: now - 7 * DAY_MILLISECONDS,
      endTime: now,
      providerId: 'provider-a',
      modelId: 'model-a',
      page: 3,
      pageSize: 50,
    })
    expect(buildUsageQuery({ ...DEFAULT_USAGE_FILTERS, range: 'all' }, 0, now)).toMatchObject({
      startTime: null,
      providerId: null,
      modelId: null,
      page: 1,
    })
  })
})

describe('usage presentation helpers', () => {
  it('formats optional token values', () => {
    expect(formatOptionalTokens(null)).toBe('—')
    expect(formatOptionalTokens(0)).toBe('0')
    expect(formatOptionalTokens(1024)).toBe('1,024')
  })

  it('formats timestamps and tolerates invalid values', () => {
    expect(formatUsageTimestamp(1_700_000_000_000)).not.toBe('—')
    expect(formatUsageTimestamp(Number.NaN)).toBe('—')
  })

  it('derives cache hit rate for summary cards', () => {
    const cards = usageSummaryCards({
      ...EMPTY_USAGE_SUMMARY,
      requestCount: 2,
      cacheHitTokens: 75,
      cacheMissTokens: 25,
    })
    expect(cards.map((card) => card.label)).toContain('缓存命中率')
    expect(cards.find((card) => card.label === '缓存命中率')?.value).toBe(
      '75.0%',
    )
    expect(
      usageSummaryCards(EMPTY_USAGE_SUMMARY).find(
        (card) => card.label === '缓存命中率',
      )?.value,
    ).toBe('—')
  })
})
