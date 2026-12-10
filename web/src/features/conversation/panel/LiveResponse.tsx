import { AlertCircle } from 'lucide-react'

import { Spinner } from '@/components/ui'
import { MarkdownView } from '@/features/markdown'
import { cn } from '@/lib/utils'
import type { LiveState } from '../model'

/** 正在生成或刚结束的临时输出；落库后的消息由 MessageCard 展示。 */
export function LiveResponse({ live }: { live: LiveState }) {
  if (!live.active && !live.hasContent) return null

  return (
    <section className={cn('live-response', live.active && 'is-active')}>
      <header className="live-heading">
        {live.active ? <Spinner /> : live.interrupted ? <AlertCircle aria-hidden="true" /> : null}
        <span>{live.active ? 'Agent 正在生成' : live.interrupted ? '输出已中断，临时内容仍保留' : '本次输出'}</span>
      </header>
      {live.cot ? (
        <details className="live-cot" open={live.active}>
          <summary>思考过程</summary>
          <MarkdownView text={live.cot} streaming={live.active} />
        </details>
      ) : null}
      {live.toolCalls.length > 0 ? (
        <div className="live-tools">
          {live.toolCalls.map((call) => (
            <div key={call.index}>
              <strong>{call.name || '工具调用'}</strong>
              <pre>{call.arguments}</pre>
            </div>
          ))}
        </div>
      ) : null}
      {live.output ? <MarkdownView text={live.output} streaming={live.active} /> : null}
      {live.usage ? (
        <div className="live-usage">
          Prompt {live.usage.promptTokens} · Completion {live.usage.completionTokens}
          {live.usage.reasoningTokens !== null ? ` · Reasoning ${live.usage.reasoningTokens}` : ''}
        </div>
      ) : null}
      {live.finishReason ? <div className="live-usage">结束原因：{live.finishReason}</div> : null}
      {live.error ? <p className="message-error">{live.error}</p> : null}
    </section>
  )
}
