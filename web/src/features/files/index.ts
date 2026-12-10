export {
  FileBrowserDialog,
  type FileBrowserDialogProps,
} from './FileBrowserDialog'
export {
  MonacoEditor,
  type MonacoEditorHandle,
  type MonacoFile,
} from './components/MonacoEditor'
export type { MonacoModule } from './monaco/setup'

/**
 * 首屏工作区初始化完成后调用。包装为动态导入，使 Monaco 与 worker 配置
 * 不会随本模块的静态依赖进入首屏主包。
 */
export function scheduleMonacoPreload(timeout?: number): void {
  void import('./monaco/setup')
    .then(({ scheduleMonacoPreload: schedule }) => {
      schedule(timeout)
    })
    .catch(() => undefined)
}
export { detectLanguage } from './language'
export {
  directoryLabel,
  fileNameFromPath,
  isContentDirty,
} from './paths'
export {
  errorMessage,
  formatReadError,
  formatWriteError,
  isHashConflict,
  isInvalidUtf8,
} from './errors'
