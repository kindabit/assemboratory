export interface MessageContentParts {
  source: string | null
  body: string
}

/** Split the backend-authored provenance line from a User message's Markdown body. */
export function splitMessageSource(text: string): MessageContentParts {
  const lineEnd = text.indexOf('\n')
  if (lineEnd < 0) return { source: null, body: text }
  const firstLine = text.slice(0, lineEnd).replace(/\r$/, '')
  const isAgentSource = firstLine.startsWith('（智能体：') && firstLine.endsWith('）')
  if (firstLine !== '（真实用户）' && firstLine !== '（异步工具）' && !isAgentSource) {
    return { source: null, body: text }
  }
  return { source: firstLine, body: text.slice(lineEnd + 1) }
}
