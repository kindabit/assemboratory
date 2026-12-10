/**
 * 服务端文件读写的错误文案。
 *
 * 后端错误本身是英文（例如 `file changed before save`），这里做少量识别，
 * 让用户看到的提示与“保留编辑内容、重新读取”的操作语义一致。
 */

export function errorMessage(error: unknown): string {
  if (error instanceof Error && error.message.trim().length > 0) {
    return error.message
  }
  if (typeof error === 'string' && error.trim().length > 0) {
    return error
  }
  if (error !== null && typeof error === 'object') {
    const message = (error as { message?: unknown }).message
    if (typeof message === 'string' && message.trim().length > 0) {
      return message
    }
    try {
      const text = JSON.stringify(error)
      if (text !== undefined && text !== '{}') {
        return text
      }
    } catch {
      // 忽略不可序列化的错误对象。
    }
  }
  return '未知错误'
}

/** 保存时服务端检测到文件在读取后又被外部修改。 */
export function isHashConflict(error: unknown): boolean {
  const message = errorMessage(error).toLowerCase()
  return (
    message.includes('file changed before save') ||
    (message.includes('hash') &&
      (message.includes('mismatch') ||
        message.includes('冲突') ||
        (message.includes('expected') && message.includes('got'))))
  )
}

export function isInvalidUtf8(error: unknown): boolean {
  return errorMessage(error).toLowerCase().includes('not valid utf-8')
}

export function formatReadError(error: unknown): string {
  const detail = errorMessage(error)
  if (isInvalidUtf8(error)) {
    return `读取失败：${detail}。服务器文件编辑器仅支持 UTF-8 文本文件。`
  }
  return `读取失败：${detail}`
}

export function formatWriteError(error: unknown): string {
  if (isHashConflict(error)) {
    return '保存失败：文件在保存前已被外部修改（hash 不一致）。编辑器内容已保留，请重新读取并合并修改后再保存。'
  }
  return `保存失败：${errorMessage(error)}。编辑器内容已保留；如果服务端文件已被外部修改，请核对后重新读取。`
}
