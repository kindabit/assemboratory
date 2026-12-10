/**
 * Monaco 官方 ESM 包在 Vite 下的 worker 接入与按需加载。
 *
 * 该模块只能通过 `import()` 动态加载：首次需要编辑器时才下载 Monaco 主体，
 * 首屏工作区初始化完成后可以调用 {@link scheduleMonacoPreload} 在空闲时预热。
 * worker 使用 Vite 的 `?worker` 导入，与官方 `integrate-esm.md` 的 Vite 方案一致。
 */

// 0.58 的 package.json exports 把 `monaco-editor/*` 映射到 `esm/vs/*.js`；
// 因此这里使用包内短路径，而不是完整文件系统路径。
import EditorWorker from 'monaco-editor/editor/editor.worker?worker'
import CssWorker from 'monaco-editor/language/css/css.worker?worker'
import HtmlWorker from 'monaco-editor/language/html/html.worker?worker'
import JsonWorker from 'monaco-editor/language/json/json.worker?worker'
import TsWorker from 'monaco-editor/language/typescript/ts.worker?worker'

export type MonacoModule = typeof import('monaco-editor')

interface MonacoEnvironmentLike {
  getWorker(workerId: string, label: string): Worker
}

let monacoPromise: Promise<MonacoModule> | null = null
let preloadScheduled = false

function createWorker(label: string): Worker {
  switch (label) {
    case 'json':
      return new JsonWorker()
    case 'css':
    case 'scss':
    case 'less':
      return new CssWorker()
    case 'html':
    case 'handlebars':
    case 'razor':
      return new HtmlWorker()
    case 'typescript':
    case 'javascript':
      return new TsWorker()
    default:
      return new EditorWorker()
  }
}

function installWorkerEnvironment(): void {
  const target = globalThis as typeof globalThis & {
    MonacoEnvironment?: MonacoEnvironmentLike
  }
  target.MonacoEnvironment = {
    getWorker: (_workerId: string, label: string) => createWorker(label),
  }
}

/**
 * 加载并返回 Monaco 模块。多次调用共享同一个 Promise；加载失败会清空缓存，
 * 下一次调用（打开编辑器或再次预热）会重新尝试。
 */
export function loadMonaco(): Promise<MonacoModule> {
  if (monacoPromise !== null) {
    return monacoPromise
  }

  installWorkerEnvironment()
  const promise: Promise<MonacoModule> = import('monaco-editor')
  monacoPromise = promise
  promise.catch(() => {
    if (monacoPromise === promise) {
      monacoPromise = null
    }
  })
  return promise
}

/**
 * 在工作区初始化完成后调用，利用浏览器空闲时间预热 Monaco。
 *
 * - 优先使用 `requestIdleCallback`，并给 idle 回调设置 `timeout`；
 * - 同时用 `setTimeout` 兜底，避免浏览器不派发 idle 回调时永远不加载；
 * - 重复调用是幂等的；加载失败不会留下失败的 Promise，稍后调用即可重试。
 */
export function scheduleMonacoPreload(timeout = 2_000): void {
  if (monacoPromise !== null || preloadScheduled) {
    return
  }
  if (typeof window === 'undefined') {
    return
  }

  preloadScheduled = true
  let finished = false
  let idleHandle: number | null = null
  let timer: ReturnType<typeof setTimeout> | null = null

  const finish = () => {
    if (finished) {
      return
    }
    finished = true
    preloadScheduled = false

    if (
      idleHandle !== null &&
      typeof window.cancelIdleCallback === 'function'
    ) {
      window.cancelIdleCallback(idleHandle)
    }
    idleHandle = null
    if (timer !== null) {
      clearTimeout(timer)
      timer = null
    }

    // 失败由 loadMonaco 清理共享 Promise；下次打开编辑器或再次调度会重试。
    void loadMonaco().catch(() => undefined)
  }

  if (typeof window.requestIdleCallback === 'function') {
    idleHandle = window.requestIdleCallback(
      () => {
        idleHandle = null
        finish()
      },
      { timeout },
    )
  }
  timer = setTimeout(finish, timeout)
}
