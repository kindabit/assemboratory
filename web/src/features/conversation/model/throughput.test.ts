import { describe, expect, it } from 'vitest'

import type { ModelDelta } from '@/types/contract'

import {
  estimateDeltaTokens,
  ThroughputWindow,
  TPS_MIN_SPAN_MS,
} from './throughput'

describe('estimateDeltaTokens', () => {
  it('ASCII 约四字符一个 token，非 ASCII 一字符一个 token', () => {
    expect(
      estimateDeltaTokens({ Output: { text: 'abcd' } } as ModelDelta),
    ).toBe(1)
    expect(
      estimateDeltaTokens({ Output: { text: '你好' } } as ModelDelta),
    ).toBe(2)
    expect(
      estimateDeltaTokens({
        ToolCallArguments: { index: 0, text: '{"a":1}' },
      } as ModelDelta),
    ).toBe(1.75)
  })

  it('Usage 与 Finish 不计入流式 token 估算', () => {
    expect(
      estimateDeltaTokens({
        Usage: {
          promptTokens: 10,
          completionTokens: 5,
          cacheHitTokens: null,
          cacheMissTokens: null,
          reasoningTokens: null,
        },
      } as ModelDelta),
    ).toBe(0)
    expect(estimateDeltaTokens({ Finish: 'Stop' } as ModelDelta)).toBe(0)
  })
})

describe('ThroughputWindow', () => {
  it('只统计最近两秒采样，并使用最小跨度避免无穷大', () => {
    const window = new ThroughputWindow()
    expect(window.tps(0)).toBeNull()

    window.record(0, 10)
    expect(window.tps(0)).toBe(10_000 / TPS_MIN_SPAN_MS)

    window.record(1_000, 10)
    expect(window.tps(1_000)).toBe(20)

    window.record(2_500, 5)
    expect(window.tps(2_500)).toBe(10)
    expect(window.totalTokens).toBe(15)
  })

  it('reset 清空窗口', () => {
    const window = new ThroughputWindow()
    window.record(100, 20)
    window.reset()
    expect(window.tps(100)).toBeNull()
    expect(window.totalTokens).toBe(0)
  })
})
