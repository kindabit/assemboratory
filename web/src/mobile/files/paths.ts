/**
 * 移动端文件页面的路径辅助函数。
 */

/**
 * 取路径所在的目录；已经是根（`/`、`C:\`）或是不含分隔符的相对路径时返回 `null`。
 */
export function parentDirectory(path: string): string | null {
  const trimmed = path.replace(/[\\/]+$/, '')
  const separator = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'))
  if (separator < 0) {
    return null
  }
  if (separator === 0) {
    return '/'
  }
  const parent = trimmed.slice(0, separator)
  return /^[A-Za-z]:$/.test(parent) ? `${parent}\\` : parent
}
