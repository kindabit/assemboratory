import { AlertCircle, LoaderCircle } from 'lucide-react'
import { MarkdownView } from '@/features/markdown'
import type { LiveState } from '../model'

export function LiveResponse({ live }: { live: LiveState }) {
  if (!live.active && !live.hasContent) return null
  return <section className="live-response">
    <header className="live-heading">{live.active ? <LoaderCircle className="spin" /> : live.interrupted ? <AlertCircle /> : null}<span>{live.active ? 'Agent 正在生成' : live.interrupted ? '输出已中断，临时内容仍保留' : '本次输出'}</span></header>
    {live.cot && <details className="live-cot" open={live.active}><summary>思考过程</summary><MarkdownView text={live.cot} streaming={live.active} /></details>}
    {live.toolCalls.length > 0 && <div className="live-tools">{live.toolCalls.map((call) => <div key={call.index}><strong>{call.name || '工具调用'}</strong><pre>{call.arguments}</pre></div>)}</div>}
    {live.output && <MarkdownView text={live.output} streaming={live.active} />}
    {live.usage && <div className="live-usage">Prompt {live.usage.promptTokens} · Completion {live.usage.completionTokens}{live.usage.reasoningTokens !== null ? ` · Reasoning ${live.usage.reasoningTokens}` : ''}</div>}
    {live.finishReason && <div className="live-usage">结束原因：{live.finishReason}</div>}
    {live.error && <p className="message-error">{live.error}</p>}
  </section>
}
