import { cjk } from '@streamdown/cjk'
import { code } from '@streamdown/code'
import { math } from '@streamdown/math'
import { createMermaidPlugin } from '@streamdown/mermaid'
import { memo } from 'react'
import { Streamdown } from 'streamdown'
import 'katex/dist/katex.min.css'
import './markdown.css'

export interface MarkdownViewProps {
  /** Markdown 源文本。 */
  text: string
  /** 仅在实时消息中为 true；不会启用打字动画。 */
  streaming?: boolean
  className?: string
}

/** 界面只有深色主题，代码高亮的明暗两槽都使用深色配色。 */
const SHIKI_THEME: ['github-dark', 'github-dark'] = ['github-dark', 'github-dark']

/** Mermaid 使用与界面一致的深蓝配色。 */
const mermaid = createMermaidPlugin({
  config: {
    theme: 'base',
    themeVariables: {
      darkMode: true,
      background: '#0e1218',
      fontFamily: 'Inter, "Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif',
      fontSize: '14px',
      primaryColor: '#16233b',
      primaryTextColor: '#e5eaf2',
      primaryBorderColor: '#2f4f86',
      secondaryColor: '#131922',
      secondaryTextColor: '#cdd5e1',
      secondaryBorderColor: '#283142',
      tertiaryColor: '#0a0d12',
      tertiaryTextColor: '#cdd5e1',
      tertiaryBorderColor: '#1c232f',
      lineColor: '#6f7d93',
      textColor: '#e5eaf2',
      mainBkg: '#16233b',
      nodeBorder: '#2f4f86',
      clusterBkg: '#11161f',
      clusterBorder: '#1c232f',
      defaultLinkColor: '#6f7d93',
      titleColor: '#e5eaf2',
      edgeLabelBackground: '#0e1218',
      actorBkg: '#16233b',
      actorBorder: '#2f4f86',
      actorTextColor: '#e5eaf2',
      signalColor: '#cdd5e1',
      signalTextColor: '#e5eaf2',
      labelBoxBkgColor: '#131922',
      labelBoxBorderColor: '#283142',
      labelTextColor: '#e5eaf2',
      loopTextColor: '#cdd5e1',
      noteBkgColor: '#16233b',
      noteBorderColor: '#2f4f86',
      noteTextColor: '#e5eaf2',
      activationBkgColor: '#1a2a47',
      sequenceNumberColor: '#0e1218',
    },
  },
})

const STREAMDOWN_PLUGINS = { code, math, mermaid, cjk }

function MarkdownViewImpl({ text, streaming = false, className }: MarkdownViewProps) {
  const rootClassName = className ? `markdown-body ${className}` : 'markdown-body'

  return (
    <div className={rootClassName}>
      <Streamdown plugins={STREAMDOWN_PLUGINS} shikiTheme={SHIKI_THEME} isAnimating={streaming}>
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
