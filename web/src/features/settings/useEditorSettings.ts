import { useCallback, useEffect, useMemo, useState } from 'react'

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
   * 传入 `null` 表示只在内存中保存设置。
   */
  storage?: Storage | null
  /** 是否监听其他标签页对同一 key 的修改，默认 true。 */
  syncAcrossTabs?: boolean
}

export interface UseEditorSettingsResult {
  settings: EditorSettings
  /** 合并局部修改；结果一定经过 normalize/clamp。 */
  updateSettings: (patch: Partial<EditorSettings>) => void
  /** 替换全部设置；结果一定经过 normalize/clamp。 */
  replaceSettings: (settings: EditorSettings) => void
  resetSettings: () => void
}

function resolveStorage(storage: Storage | null | undefined): Storage | null {
  if (storage !== undefined) {
    return storage
  }
  try {
    return typeof window === 'undefined' ? null : window.localStorage
  } catch {
    return null
  }
}

/**
 * 管理编辑器设置：初始化时读取 localStorage，修改时自动写回。
 *
 * 读取与写入都经过 `normalizeEditorSettings`，因此旧版 snake_case/PascalCase
 * 数据可以平滑迁移，越界的 `spaceCount` 也会被 clamp 到 1–8。
 */
export function useEditorSettings(
  options: UseEditorSettingsOptions = {},
): UseEditorSettingsResult {
  const { storage, syncAcrossTabs = true } = options
  const resolvedStorage = useMemo(() => resolveStorage(storage), [storage])
  const [settings, setSettings] = useState<EditorSettings>(() =>
    loadEditorSettings(resolvedStorage),
  )

  // 初始化时已经把旧数据归一化；写回一次可顺便完成存储格式迁移。
  useEffect(() => {
    saveEditorSettings(settings, resolvedStorage)
  }, [settings, resolvedStorage])

  useEffect(() => {
    if (!syncAcrossTabs || typeof window === 'undefined') {
      return
    }
    const onStorage = (event: StorageEvent) => {
      if (event.key !== EDITOR_SETTINGS_STORAGE_KEY) {
        return
      }
      setSettings(
        event.newValue === null
          ? { ...DEFAULT_EDITOR_SETTINGS }
          : loadEditorSettings({
              getItem: () => event.newValue,
            }),
      )
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [syncAcrossTabs])

  const updateSettings = useCallback((patch: Partial<EditorSettings>) => {
    setSettings((previous) =>
      normalizeEditorSettings({ ...previous, ...patch }),
    )
  }, [])

  const replaceSettings = useCallback((next: EditorSettings) => {
    setSettings(normalizeEditorSettings(next))
  }, [])

  const resetSettings = useCallback(() => {
    setSettings({ ...DEFAULT_EDITOR_SETTINGS })
  }, [])

  return { settings, updateSettings, replaceSettings, resetSettings }
}
