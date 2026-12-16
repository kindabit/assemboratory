import { memo, useCallback, useMemo } from 'react'
import { ArrowDown, ArrowDownToLine, CornerDownRight, History } from 'lucide-react'

import { Button, EmptyState, IconButton } from '@/components/ui'
import { MarkdownView } from '@/features/markdown'
import { MediaList } from '@/features/media'
import { userMessageCutIn } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { useStickyScroll } from '@/lib/useStickyScroll'
import { cn } from '@/lib/utils'
import type { Message, MessageType } from '@/types/contract'
import type { ConversationState } from '../model'
import type { ConversationStore } from '../store'
import { LiveResponse } from './LiveResponse'
import { splitMessageSource } from './messageContent'

const timeFormat = new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit' })

const MESSAGE_LABELS: Record<MessageType, string> = {
  User: '你',
  System: '系统',
  Cot: '思考过程',
  Output: 'Agent',
  ToolCall: '工具调用',
  ToolResult: '工具结果',
}

function formatTime(timestamp: number): string {
  return timeFormat.format(timestamp)
}

/** 工具参数或结果的第一行有效文本，用作折叠状态的预览。 */
function previewLine(text: string | null): string {
  const head = text?.slice(0, 2000) ?? ''
  return head.split('\n').find((line) => line.trim() !== '')?.trim() ?? ''
}

function UserMessageContent({ text }: { text: string }) {
  const { source, body } = splitMessageSource(text)
  return (
    <>
      {source && <div className="message-source">{source}</div>}
      {body && <div className="message-user-text">{body}</div>}
    </>
  )
}

function MessageBody({ message }: { message: Message }) {
  switch (message.messageType) {
    case 'User':
      return <UserMessageContent text={message.text ?? ''} />
    case 'Cot':
      return (
        <details className="message-cot">
          <summary>思考过程 · 点击展开</summary>
          <MarkdownView text={message.text ?? ''} />
        </details>
      )
    case 'ToolCall':
      return (
        <details className="message-tool">
          <summary>
            <span className="message-tool-preview">{previewLine(message.toolArguments) || '无参数'}</span>
          </summary>
          <code>{message.toolCallId}</code>
          <pre>{message.toolArguments}</pre>
        </details>
      )
    case 'ToolResult':
      return (
        <details className="message-tool-result">
          <summary>
            <span className="message-tool-preview">{previewLine(message.text) || '无内容'}</span>
          </summary>
          <pre>{message.text}</pre>
        </details>
      )
    default:
      return <MarkdownView text={message.text ?? ''} />
  }
}

export interface MessageCardProps {
  message: Message
  /** 仍在 inbox 中、尚未被 Agent 处理的待发送消息。 */
  inbox?: boolean
  onError(message: string): void
}

export const MessageCard = memo(function MessageCard({ message, inbox = false, onError }: MessageCardProps) {
  const { messageType } = message
  const label = inbox ? '待发送' : messageType === 'ToolCall' ? (message.toolName ?? MESSAGE_LABELS.ToolCall) : MESSAGE_LABELS[messageType]

  async function cutIn() {
    try {
      await userMessageCutIn(message.id)
    } catch (error) {
      onError(`插队失败：${errorMessage(error)}`)
    }
  }

  return (
    <article className={cn('message-card', `message-${messageType.toLowerCase()}`, inbox && 'message-inbox')} data-message-id={message.id} data-inbox={inbox}>
      <header className="message-meta">
        <span>{label}</span>
        <time>{formatTime(message.createdAt)}</time>
        {inbox && !message.cutIn ? (
          <Button variant="ghost" size="sm" onClick={() => void cutIn()}>
            <CornerDownRight />
            插队
          </Button>
        ) : null}
      </header>
      <MessageBody message={message} />
      <MediaList medias={message.medias} />
    </article>
  )
})

export interface MessageListProps {
  store: ConversationStore
  state: ConversationState
  onError(message: string): void
}

export function MessageList({ store, state, onError }: MessageListProps) {
  const setFollowOutput = useCallback((locked: boolean) => store.setFollowOutput(locked), [store])
  const { viewportRef: viewport, onScroll, scrollToBottom } = useStickyScroll({
    locked: state.followOutput,
    onLockedChange: setFollowOutput,
  })
  const { messages, inboxIds } = useMemo(() => {
    const merged = [...state.messages, ...state.inbox].sort((left, right) => left.createdAt - right.createdAt || left.id - right.id)
    return { messages: merged, inboxIds: new Set(state.inbox.map((item) => item.id)) }
  }, [state.messages, state.inbox])

  async function loadHistory() {
    const node = viewport.current
    const before = state.history.oldestMessageId
    if (!node || before === null || state.history.loading) return
    const selector = `[data-message-id="${before}"][data-inbox="false"]`
    const anchor = node.querySelector(selector)
    const previousTop = anchor?.getBoundingClientRect().top
    const previousScroll = node.scrollTop
    await store.loadOlderHistory()
    requestAnimationFrame(() => {
      const nextAnchor = node.querySelector(selector)
      if (nextAnchor && previousTop !== undefined) {
        const delta = nextAnchor.getBoundingClientRect().top - previousTop
        node.scrollTop = previousScroll + delta
      }
    })
  }

  function jumpToBottom() {
    scrollToBottom()
    store.setFollowOutput(true)
  }

  return (
    <div className="message-stream">
      <div className="message-viewport" ref={viewport} onScroll={onScroll}>
        <div className="message-column">
          {state.history.hasMore ? (
            <Button variant="outline" size="sm" className="history-button" disabled={state.history.loading} onClick={() => void loadHistory()}>
              <History />
              {state.history.loading ? '读取中…' : '加载更早消息'}
            </Button>
          ) : null}
          {state.history.error ? <p className="message-error">{state.history.error}</p> : null}
          {messages.length === 0 && !state.live.hasContent ? (
            <EmptyState icon={<ArrowDownToLine />} title="从一个想法开始" description="发送消息，或让 Agent 在当前工作目录中执行一项任务。" className="conversation-empty" />
          ) : null}
          {messages.map((message) => {
            const inbox = inboxIds.has(message.id)
            return <MessageCard key={`${inbox ? 'inbox' : 'message'}-${message.id}`} message={message} inbox={inbox} onError={onError} />
          })}
          <LiveResponse live={state.live} />
        </div>
      </div>
      {!state.followOutput ? (
        <IconButton
          className="message-jump-button"
          label="滚动到底部"
          tooltip="滚动到底部并锁定最新输出"
          side="top"
          size="icon"
          onClick={jumpToBottom}
        >
          <ArrowDown aria-hidden="true" />
        </IconButton>
      ) : null}
    </div>
  )
}
