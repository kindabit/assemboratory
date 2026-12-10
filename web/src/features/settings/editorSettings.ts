/**
 * 编辑器设置的纯函数层。
 *
 * 存储键与旧版前端保持一致，读取时同时兼容旧版的 PascalCase 枚举值、
 * snake_case 字段名以及新版的 kebab-case 值。
 */

export const EDITOR_SETTINGS_STORAGE_KEY = 'assemboratory.settings.v1'

export const MIN_SPACE_COUNT = 1
export const MAX_SPACE_COUNT = 8
export const DEFAULT_SPACE_COUNT = 4

export type SendMode = 'ctrl-enter' | 'enter'
export type TabMode = 'spaces' | 'tab'

export interface EditorSettings {
  /** `ctrl-enter`：Ctrl/⌘ + Enter 发送，Enter 换行。 */
  sendMode: SendMode
  /** `spaces`：Tab 插入空格；`tab`：Tab 插入制表符。 */
  tabMode: TabMode
  /** Tab 插入的空格数，始终位于 1–8。 */
  spaceCount: number
}

export const DEFAULT_EDITOR_SETTINGS: Readonly<EditorSettings> = Object.freeze({
  sendMode: 'ctrl-enter',
  tabMode: 'spaces',
  spaceCount: DEFAULT_SPACE_COUNT,
})

function asRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null
}

function readField(
  source: Record<string, unknown>,
  camelKey: string,
  snakeKey: string,
): unknown {
  return source[camelKey] ?? source[snakeKey]
}

function normalizeSendMode(value: unknown): SendMode {
  if (typeof value !== 'string') {
    return DEFAULT_EDITOR_SETTINGS.sendMode
  }
  switch (value.trim().toLowerCase().replace(/[_\s]/g, '-')) {
    case 'ctrl-enter':
    case 'ctrlenter':
    case 'ctrl+enter':
    case 'mod-enter':
    case 'modenter':
      return 'ctrl-enter'
    case 'enter':
      return 'enter'
    default:
      return DEFAULT_EDITOR_SETTINGS.sendMode
  }
}

function normalizeTabMode(value: unknown): TabMode {
  if (typeof value !== 'string') {
    return DEFAULT_EDITOR_SETTINGS.tabMode
  }
  switch (value.trim().toLowerCase()) {
    case 'spaces':
    case 'space':
      return 'spaces'
    case 'tab':
    case 'tabs':
      return 'tab'
    default:
      return DEFAULT_EDITOR_SETTINGS.tabMode
  }
}

export function clampSpaceCount(value: number): number {
  if (!Number.isFinite(value)) {
    return DEFAULT_SPACE_COUNT
  }
  return Math.min(MAX_SPACE_COUNT, Math.max(MIN_SPACE_COUNT, Math.round(value)))
}

function normalizeSpaceCount(value: unknown): number {
  if (typeof value === 'number') {
    return clampSpaceCount(value)
  }
  if (typeof value === 'string' && value.trim() !== '') {
    const parsed = Number(value)
    return Number.isFinite(parsed)
      ? clampSpaceCount(parsed)
      : DEFAULT_SPACE_COUNT
  }
  return DEFAULT_SPACE_COUNT
}

/**
 * 将任意来源（旧存储、手工编辑的 JSON、组件回调）归一化为合法设置。
 * 缺失字段回落默认值，越界空格数会被 clamp 到 1–8。
 */
export function normalizeEditorSettings(value: unknown): EditorSettings {
  const source = asRecord(value)
  if (!source) {
    return { ...DEFAULT_EDITOR_SETTINGS }
  }
  return {
    sendMode: normalizeSendMode(readField(source, 'sendMode', 'send_mode')),
    tabMode: normalizeTabMode(readField(source, 'tabMode', 'tab_mode')),
    spaceCount: normalizeSpaceCount(
      readField(source, 'spaceCount', 'space_count'),
    ),
  }
}

/** 解析 localStorage 中的原始字符串；损坏或缺失时返回默认值。 */
export function parseEditorSettings(raw: string | null | undefined): EditorSettings {
  if (raw === null || raw === undefined || raw.trim() === '') {
    return { ...DEFAULT_EDITOR_SETTINGS }
  }
  try {
    return normalizeEditorSettings(JSON.parse(raw))
  } catch {
    return { ...DEFAULT_EDITOR_SETTINGS }
  }
}

export function serializeEditorSettings(settings: EditorSettings): string {
  return JSON.stringify(normalizeEditorSettings(settings))
}

/** 浏览器本地存储；隐私模式等环境下不可用时返回 null。 */
function browserStorage(): Storage | null {
  try {
    if (typeof window === 'undefined') {
      return null
    }
    return window.localStorage
  } catch {
    // 隐私模式或服务端渲染环境可能禁用 localStorage。
    return null
  }
}

export function loadEditorSettings(
  storage: Pick<Storage, 'getItem'> | null = browserStorage(),
): EditorSettings {
  if (!storage) {
    return { ...DEFAULT_EDITOR_SETTINGS }
  }
  try {
    return parseEditorSettings(storage.getItem(EDITOR_SETTINGS_STORAGE_KEY))
  } catch {
    return { ...DEFAULT_EDITOR_SETTINGS }
  }
}

export function saveEditorSettings(
  settings: EditorSettings,
  storage: Pick<Storage, 'setItem'> | null = browserStorage(),
): void {
  if (!storage) {
    return
  }
  try {
    storage.setItem(
      EDITOR_SETTINGS_STORAGE_KEY,
      serializeEditorSettings(settings),
    )
  } catch {
    // 配额耗尽或被禁用时不应影响编辑器的正常使用。
  }
}

export function sendModeHint(mode: SendMode): string {
  return mode === 'enter'
    ? 'Enter 发送 · Shift + Enter 换行'
    : 'Ctrl / ⌘ + Enter 发送 · Enter 换行'
}

export function tabModeHint(mode: TabMode, spaceCount: number): string {
  return mode === 'tab'
    ? 'Tab 插入制表符'
    : `Tab 插入 ${clampSpaceCount(spaceCount)} 个空格`
}

type ComposingKeyboardEvent = Pick<KeyboardEvent, 'isComposing' | 'keyCode'> & {
  nativeEvent?: Pick<KeyboardEvent, 'isComposing' | 'keyCode'>
}

/**
 * 输入法组合输入期间（例如中文候选词尚未确认）不能触发发送。
 * React 的合成事件在部分浏览器上不会同步 `isComposing`，因此同时检查 keyCode 229。
 */
export function isImeComposing(event: ComposingKeyboardEvent): boolean {
  const source = event.nativeEvent ?? event
  return source.isComposing === true || source.keyCode === 229
}

export type EditorSendIntent = 'send' | 'newline' | 'none'

/**
 * 给出 textarea 的 keydown 处理建议，供消息编辑器统一使用设置与 IME 规则。
 * 返回值 `none` 表示不拦截浏览器默认行为。
 */
export function editorSendIntent(
  event: Pick<
    KeyboardEvent,
    'key' | 'shiftKey' | 'ctrlKey' | 'metaKey' | 'isComposing' | 'keyCode'
  > & {
    nativeEvent?: Pick<KeyboardEvent, 'isComposing' | 'keyCode'>
  },
  settings: EditorSettings,
): EditorSendIntent {
  if (event.key !== 'Enter') {
    return 'none'
  }
  if (isImeComposing(event)) {
    return 'none'
  }
  if (settings.sendMode === 'enter') {
    return event.shiftKey ? 'newline' : 'send'
  }
  return event.ctrlKey || event.metaKey ? 'send' : 'none'
}
