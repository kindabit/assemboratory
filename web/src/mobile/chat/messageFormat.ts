import type { MessageType } from '@/types/contract'

const timeFormat = new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit' })

export const MESSAGE_LABELS: Record<MessageType, string> = {
  User: '你',
  System: '系统',
  Cot: '思考过程',
  Output: 'Agent',
  ToolCall: '工具调用',
  ToolResult: '工具结果',
}

export function formatTime(timestamp: number): string {
  return timeFormat.format(timestamp)
}

/** 工具参数或结果的第一行有效文本，用作折叠状态的预览。 */
export function previewLine(text: string | null): string {
  const head = text?.slice(0, 2000) ?? ''
  return head.split('\n').find((line) => line.trim() !== '')?.trim() ?? ''
}
