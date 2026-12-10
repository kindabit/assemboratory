import { describe, expect, it } from 'vitest'

import {
  DEFAULT_EDITOR_SETTINGS,
  EDITOR_SETTINGS_STORAGE_KEY,
  clampSpaceCount,
  editorSendIntent,
  isImeComposing,
  loadEditorSettings,
  normalizeEditorSettings,
  parseEditorSettings,
  saveEditorSettings,
  sendModeHint,
  tabModeHint,
} from './editorSettings'

describe('editor settings', () => {
  it('uses the documented defaults', () => {
    expect(DEFAULT_EDITOR_SETTINGS).toEqual({
      sendMode: 'ctrl-enter',
      tabMode: 'spaces',
      spaceCount: 4,
    })
  })

  it('reads the legacy snake_case and PascalCase payload', () => {
    expect(
      parseEditorSettings(
        JSON.stringify({
          send_mode: 'Enter',
          tab_mode: 'Tab',
          space_count: 2,
        }),
      ),
    ).toEqual({ sendMode: 'enter', tabMode: 'tab', spaceCount: 2 })
    expect(
      parseEditorSettings(
        JSON.stringify({
          sendMode: 'CtrlEnter',
          tabMode: 'Spaces',
          spaceCount: '6',
        }),
      ),
    ).toEqual({ sendMode: 'ctrl-enter', tabMode: 'spaces', spaceCount: 6 })
  })

  it('falls back for malformed or missing data', () => {
    expect(parseEditorSettings(null)).toEqual(DEFAULT_EDITOR_SETTINGS)
    expect(parseEditorSettings('{not json')).toEqual(DEFAULT_EDITOR_SETTINGS)
    expect(parseEditorSettings('{}')).toEqual(DEFAULT_EDITOR_SETTINGS)
    expect(
      parseEditorSettings(
        JSON.stringify({ sendMode: 'unknown', tabMode: 'unknown' }),
      ),
    ).toEqual(DEFAULT_EDITOR_SETTINGS)
  })

  it('clamps space counts to 1–8 and rounds fractions', () => {
    expect(clampSpaceCount(-10)).toBe(1)
    expect(clampSpaceCount(0)).toBe(1)
    expect(clampSpaceCount(3.6)).toBe(4)
    expect(clampSpaceCount(99)).toBe(8)
    expect(clampSpaceCount(Number.NaN)).toBe(4)
    expect(
      normalizeEditorSettings({ send_mode: 'Enter', space_count: 0 }),
    ).toEqual({ sendMode: 'enter', tabMode: 'spaces', spaceCount: 1 })
    expect(
      normalizeEditorSettings({ send_mode: 'Enter', space_count: 99 }),
    ).toEqual({ sendMode: 'enter', tabMode: 'spaces', spaceCount: 8 })
  })

  it('loads and saves through the configured storage', () => {
    const values = new Map<string, string>()
    const storage = {
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => {
        values.set(key, value)
      },
    }
    expect(loadEditorSettings(storage)).toEqual(DEFAULT_EDITOR_SETTINGS)

    saveEditorSettings(
      { sendMode: 'enter', tabMode: 'tab', spaceCount: 8 },
      storage,
    )
    expect(values.get(EDITOR_SETTINGS_STORAGE_KEY)).toBe(
      JSON.stringify({ sendMode: 'enter', tabMode: 'tab', spaceCount: 8 }),
    )
    expect(loadEditorSettings(storage)).toEqual({
      sendMode: 'enter',
      tabMode: 'tab',
      spaceCount: 8,
    })
  })

  it('describes the active shortcuts', () => {
    expect(sendModeHint('ctrl-enter')).toContain('Ctrl')
    expect(sendModeHint('enter')).toContain('Shift + Enter')
    expect(tabModeHint('spaces', 2)).toBe('Tab 插入 2 个空格')
    expect(tabModeHint('tab', 2)).toBe('Tab 插入制表符')
  })

  it('never sends while an IME composition is active', () => {
    expect(isImeComposing({ isComposing: true, keyCode: 13 })).toBe(true)
    expect(isImeComposing({ isComposing: false, keyCode: 229 })).toBe(true)
    expect(isImeComposing({ isComposing: false, keyCode: 13 })).toBe(false)

    const event = {
      key: 'Enter',
      shiftKey: false,
      ctrlKey: false,
      metaKey: false,
      isComposing: true,
      keyCode: 13,
    }
    expect(editorSendIntent(event, DEFAULT_EDITOR_SETTINGS)).toBe('none')
  })

  it('implements both send modes', () => {
    const base = {
      key: 'Enter',
      shiftKey: false,
      ctrlKey: false,
      metaKey: false,
      isComposing: false,
      keyCode: 13,
    }
    expect(editorSendIntent(base, DEFAULT_EDITOR_SETTINGS)).toBe('none')
    expect(
      editorSendIntent(
        { ...base, ctrlKey: true },
        DEFAULT_EDITOR_SETTINGS,
      ),
    ).toBe('send')
    expect(
      editorSendIntent(
        { ...base, metaKey: true },
        DEFAULT_EDITOR_SETTINGS,
      ),
    ).toBe('send')
    expect(
      editorSendIntent(base, { ...DEFAULT_EDITOR_SETTINGS, sendMode: 'enter' }),
    ).toBe('send')
    expect(
      editorSendIntent(
        { ...base, shiftKey: true },
        { ...DEFAULT_EDITOR_SETTINGS, sendMode: 'enter' },
      ),
    ).toBe('newline')
    expect(
      editorSendIntent(
        { ...base, key: 'a' },
        { ...DEFAULT_EDITOR_SETTINGS, sendMode: 'enter' },
      ),
    ).toBe('none')
  })
})
