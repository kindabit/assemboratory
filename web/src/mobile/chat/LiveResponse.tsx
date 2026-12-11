import { AlertCircle } from 'lucide-react'

import { Spinner } from '@/components/ui'
import type { LiveState } from '@/features/conversation/model'
import { MarkdownView } from '@/features/markdown'
import { cn } from '@/lib/utils'

/** 正在生成或刚结束的临时输出；落库后的消息由 `MobileMessageCard` 展示。 */
export function MobileLiveResponse({ live }: { live: LiveState }) {
  if (!live.active && !live.hasContent) return null

  const heading = live.active ? (live.output ? 'Agent 正在生成' : 'Agent 正在思考') : live.interrupted ? '输出已中断，临时内容仍保留' : '本次输出'

  return (
    <section className={cn('m-live', live.active && 'is-active')}>
      <header className="m-live__head">
        {live.active ? <Spinner /> : live.interrupted ? <AlertCircle aria-hidden="true" /> : null}
        <span>{heading}</span>
      </header>

      {/* 思考过程默认收起：手机屏幕窄，输出正文优先。 */}
      {live.cot ? (
        <details className="m-fold m-fold--cot">
          <summary>思考过程</summary>
          <div className="m-fold__body">
            <MarkdownView text={live.cot} streaming={live.active} />
          </div>
        </details>
      ) : null}

      {live.toolCalls.map((call) => (
        <details className="m-fold" key={call.index}>
          <summary>
            <span className="m-fold__preview">{call.name || '工具调用'}</span>
          </summary>
          <pre className="m-fold__pre">{call.arguments}</pre>
        </details>
      ))}

      {live.output ? <MarkdownView text={live.output} streaming={live.active} /> : null}
      {live.error ? <p className="m-msg__error">{live.error}</p> : null}
    </section>
  )
}
