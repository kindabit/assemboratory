import { useCallback, useEffect, useState } from 'react'

import {
  DEFAULT_EDITOR_SETTINGS,
  EDITOR_SETTINGS_STORAGE_KEY,
  loadEditorSettings,
  normalizeEditorSettings,
  saveEditorSettings,
  type EditorSettings,
} from './editorSettings'

export interface UseEditorSettingsOptions {
  /**
   * 注入存储实现，便于测试或让宿主决定是否持久化。
   * 传入 `null` 表示只在内存中保存设置；省略时使用浏览器 localStorage。
   */
  storage?: Storage | null
}

export interface UseEditorSettingsResult {
  settings: EditorSettings
  /** 合并局部修改；结果一定经过 normalize/clamp。 */
  updateSettings: (patch: Partial<EditorSettings>) => void
}

/**
 * 管理编辑器设置：初始化时读取存储，修改时自动写回，并跟随其他标签页的修改。
 *
 * 读取与写入都经过 `normalizeEditorSettings`，因此旧版 snake_case/PascalCase
 * 数据可以平滑迁移，越界的 `spaceCount` 也会被 clamp 到 1–8。
 */
export function useEditorSettings({ storage }: UseEditorSettingsOptions = {}): UseEditorSettingsResult {
  const [settings, setSettings] = useState<EditorSettings>(() => loadEditorSettings(storage))

  // 初始化时已经把旧数据归一化；写回一次可顺便完成存储格式迁移。
  useEffect(() => {
    saveEditorSettings(settings, storage)
  }, [settings, storage])

  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== EDITOR_SETTINGS_STORAGE_KEY) {
        return
      }
      setSettings(event.newValue === null ? { ...DEFAULT_EDITOR_SETTINGS } : loadEditorSettings({ getItem: () => event.newValue }))
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [])

  const updateSettings = useCallback((patch: Partial<EditorSettings>) => {
    setSettings((previous) => normalizeEditorSettings({ ...previous, ...patch }))
  }, [])

  return { settings, updateSettings }
}
