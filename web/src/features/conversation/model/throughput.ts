import type { ModelDelta } from '@/types/contract'

/** 只统计最近 2 秒内的增量，避免长推理的平均值掩盖当前速度。 */
export const TPS_WINDOW_MS = 2_000
/** 窗口跨度下限，避免首个采样给出无穷大的 TPS。 */
export const TPS_MIN_SPAN_MS = 400

/**
 * 仅用于流式期间的粗略值；推理结束后以服务端 usage 为准。
 * ASCII 约 4 字符/token，非 ASCII 约 1 字符/token。
 */
export function estimateDeltaTokens(delta: ModelDelta): number {
  let text: string
  if ('Cot' in delta) {
    text = delta.Cot.text
  } else if ('Output' in delta) {
    text = delta.Output.text
  } else if ('ToolCallId' in delta) {
    text = delta.ToolCallId.text
  } else if ('ToolCallName' in delta) {
    text = delta.ToolCallName.text
  } else if ('ToolCallArguments' in delta) {
    text = delta.ToolCallArguments.text
  } else {
    return 0
  }

  let tokens = 0
  for (const character of text) {
    tokens += character.codePointAt(0)! <= 0x7f ? 0.25 : 1
  }
  return tokens
}

interface ThroughputSample {
  readonly at: number
  readonly tokens: number
}

/** 滑动窗口吞吐量估算；时间戳由调用方注入，便于测试。 */
export class ThroughputWindow {
  private samples: ThroughputSample[] = []
  private tokens = 0

  reset(): void {
    this.samples = []
    this.tokens = 0
  }

  record(at: number, tokens: number): void {
    if (!Number.isFinite(tokens) || tokens <= 0) {
      return
    }
    this.samples.push({ at, tokens })
    this.tokens += tokens
    this.prune(at)
  }

  tps(now: number): number | null {
    this.prune(now)
    const first = this.samples[0]
    if (first === undefined) {
      return null
    }
    const span = Math.max(now - first.at, TPS_MIN_SPAN_MS)
    return (this.tokens * 1000) / span
  }

  /** 当前窗口内的 token 总数；测试和调试使用。 */
  get totalTokens(): number {
    return this.tokens
  }

  private prune(now: number): void {
    let expired = 0
    while (expired < this.samples.length) {
      const sample = this.samples[expired]
      if (sample === undefined || now - sample.at <= TPS_WINDOW_MS) {
        break
      }
      this.tokens -= sample.tokens
      expired += 1
    }
    if (expired > 0) {
      this.samples = this.samples.slice(expired)
    }
    if (this.samples.length === 0) {
      this.tokens = 0
    }
  }
}
