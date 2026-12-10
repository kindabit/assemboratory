/**
 * 文件路径与编辑状态的纯函数。
 *
 * 这里的函数不依赖浏览器 API，便于在 Vitest 中直接覆盖。
 */

/** 取路径最后一段；目录根（`/`、`C:\`）保留原样。 */
export function fileNameFromPath(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '')
  if (trimmed.length === 0 || /^[A-Za-z]:$/.test(trimmed)) {
    return path
  }
  const separator = Math.max(
    trimmed.lastIndexOf('/'),
    trimmed.lastIndexOf('\\'),
  )
  return separator >= 0 ? trimmed.slice(separator + 1) : trimmed
}

/** 虚拟根在界面上显示的文案。 */
export function directoryLabel(path: string | null): string {
  return path ?? '文件系统根目录'
}

/** 编辑器内容与最近一次保存/读取的内容是否不同。 */
export function isContentDirty(content: string, baseline: string): boolean {
  return content !== baseline
}
