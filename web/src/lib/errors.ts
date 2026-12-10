/**
 * 把任意抛出值转成可以展示给用户的文本。
 *
 * 依次尝试：`Error.message`、字符串、对象上的 `message` 字段、可序列化的 JSON；
 * 都拿不到时返回 `fallback`。空白的消息视为没有内容。
 */
export function errorMessage(error: unknown, fallback = '未知错误'): string {
  if (error instanceof Error && error.message.trim() !== '') {
    return error.message
  }
  if (typeof error === 'string' && error.trim() !== '') {
    return error
  }
  if (error !== null && typeof error === 'object') {
    const { message } = error as { message?: unknown }
    if (typeof message === 'string' && message.trim() !== '') {
      return message
    }
    try {
      const text = JSON.stringify(error)
      if (text !== undefined && text !== '{}') {
        return text
      }
    } catch {
      // 不可序列化的对象没有可展示的内容。
    }
  }
  return fallback
}
