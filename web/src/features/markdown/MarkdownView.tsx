import { cjk } from '@streamdown/cjk'
import { code } from '@streamdown/code'
import { math } from '@streamdown/math'
import { mermaid } from '@streamdown/mermaid'
import { memo } from 'react'
import { Streamdown } from 'streamdown'
import 'katex/dist/katex.min.css'
import '../../styles/markdown.css'

export interface MarkdownViewProps {
  /** Markdown 源文本。 */
  text: string
  /** 仅在实时消息中为 true；不会启用打字动画。 */
  streaming?: boolean
  className?: string
}

const STREAMDOWN_PLUGINS = { code, math, mermaid, cjk }

function MarkdownViewImpl({
  text,
  streaming = false,
  className,
}: MarkdownViewProps) {
  const rootClassName = className
    ? `markdown-body ${className}`
    : 'markdown-body'

  return (
    <div className={rootClassName}>
      <Streamdown plugins={STREAMDOWN_PLUGINS} isAnimating={streaming}>
        {text}
      </Streamdown>
    </div>
  )
}

/**
 * Markdown 视图。
 *
 * 历史消息使用 React.memo 保持稳定；流式消息只把 `isAnimating` 交给
 * Streamdown，不启用 `animated`，因此不会引入额外的打字动画节奏。
 * 未闭合 Markdown 的愈合完全由 Streamdown 默认的 parseIncompleteMarkdown
 * / remend 处理。
 */
export const MarkdownView = memo(MarkdownViewImpl)
MarkdownView.displayName = 'MarkdownView'

export default MarkdownView
