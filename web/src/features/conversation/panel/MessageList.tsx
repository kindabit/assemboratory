import { memo, useLayoutEffect, useRef } from 'react'
import { ArrowDownToLine, CornerDownRight, History } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { MediaList } from '@/features/media'
import { MarkdownView } from '@/features/markdown'
import { userMessageCutIn } from '@/lib/api'
import type { ConversationStore } from '../store'
import type { ConversationState } from '../model'
import type { Message } from '@/types/contract'
import { LiveResponse } from './LiveResponse'
import { splitMessageSource } from './messageContent'

function formatTime(timestamp: number) {
  return new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit' }).format(timestamp)
}

function UserMessageContent({ text }: { text: string }) {
  const { source, body } = splitMessageSource(text)
  return <>
    {source && <div className="message-source">{source}</div>}
    {body && <div className="message-user-text">{body}</div>}
  </>
}

export const MessageCard = memo(function MessageCard({ message, inbox = false, onError }: { message: Message; inbox?: boolean; onError(message: string): void }) {  const type = message.messageType
  const label = inbox ? 'Inbox' : type === 'User' ? '你' : type === 'System' ? 'System' : type === 'Cot' ? '思考过程' : type === 'ToolCall' ? message.toolName ?? '工具调用' : type === 'ToolResult' ? '工具结果' : 'Agent'
  async function cutIn() {
    try { await userMessageCutIn(message.id) }
    catch (error) { onError(`插队失败：${error instanceof Error ? error.message : String(error)}`) }
  }
  const content = type === 'Cot'
    ? <details className="message-cot"><summary>思考过程 · 点击展开</summary><MarkdownView text={message.text ?? ''} /></details>
    : type === 'ToolCall'
      ? <div className="message-tool"><code>{message.toolCallId}</code><pre>{message.toolArguments}</pre></div>
      : type === 'ToolResult'
        ? <pre className="message-tool-result">{message.text}</pre>
        : type === 'User'
          ? <UserMessageContent text={message.text ?? ''} />
          : <MarkdownView text={message.text ?? ''} />
  return <article className={`message-card message-${type.toLowerCase()} ${inbox ? 'message-inbox' : ''}`} data-message-id={message.id} data-inbox={inbox}>
    <header className="message-meta"><span>{label}</span>{type === 'User' && !inbox && <em>用户</em>}<time>{formatTime(message.createdAt)}</time>{inbox && !message.cutIn && <Button variant="ghost" size="sm" onClick={() => void cutIn()}><CornerDownRight />插队</Button>}</header>
    {content}
    <MediaList medias={message.medias} />
  </article>
})

export function MessageList({ store, state, onError }: { store: ConversationStore; state: ConversationState; onError(message: string): void }) {
  const viewport = useRef<HTMLDivElement>(null)
  const messages = [...state.messages, ...state.inbox].sort((left, right) => left.createdAt - right.createdAt || left.id - right.id)

  useLayoutEffect(() => {
    const node = viewport.current
    if (node && state.followOutput) node.scrollTop = node.scrollHeight
  }, [state.followOutput, state.messageVersion, state.live])

  async function loadHistory() {
    const node = viewport.current
    const before = state.history.oldestMessageId
    if (!node || before === null || state.history.loading) return
    const anchor = node.querySelector(`[data-message-id="${before}"][data-inbox="false"]`)
    const previousTop = anchor?.getBoundingClientRect().top
    const previousScroll = node.scrollTop
    await store.loadOlderHistory()
    requestAnimationFrame(() => {
      const nextAnchor = node.querySelector(`[data-message-id="${before}"][data-inbox="false"]`)
      if (nextAnchor && previousTop !== undefined) {
        const delta = nextAnchor.getBoundingClientRect().top - previousTop
        node.scrollTop = previousScroll + delta
      }
    })
  }

  return <div className="message-viewport" ref={viewport} onScroll={(event) => {
    const node = event.currentTarget
    store.setFollowOutput(node.scrollHeight - node.scrollTop - node.clientHeight < 48)
  }}>
    <div className="message-column">
      {state.history.hasMore && <Button variant="outline" size="sm" className="history-button" disabled={state.history.loading} onClick={() => void loadHistory()}><History />{state.history.loading ? '读取中…' : '加载更早消息'}</Button>}
      {state.history.error && <p className="message-error">{state.history.error}</p>}
      {messages.length === 0 && !state.live.hasContent && <div className="conversation-empty"><ArrowDownToLine /><h3>从一个想法开始</h3><p>发送消息，或让 Agent 在当前工作目录中执行一项任务。</p></div>}
      {messages.map((message) => {
        const inbox = state.inbox.some((item) => item.id === message.id)
        return <MessageCard key={`${inbox ? 'inbox' : 'message'}-${message.id}`} message={message} inbox={inbox} onError={onError} />
      })}
      <LiveResponse live={state.live} />
    </div>
  </div>
}
