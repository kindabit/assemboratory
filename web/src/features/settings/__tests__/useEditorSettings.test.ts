import { beforeEach, describe, expect, it } from 'vitest'
import { act, renderHook, waitFor } from '@testing-library/react'

import {
  DEFAULT_EDITOR_SETTINGS,
  EDITOR_SETTINGS_STORAGE_KEY,
} from '../editorSettings'
import { useEditorSettings } from '../useEditorSettings'

beforeEach(() => {
  window.localStorage.clear()
})

describe('useEditorSettings', () => {
  it('reads legacy settings, clamps them and migrates the stored format', async () => {
    window.localStorage.setItem(
      EDITOR_SETTINGS_STORAGE_KEY,
      JSON.stringify({
        send_mode: 'Enter',
        tab_mode: 'Spaces',
        space_count: 99,
      }),
    )

    const { result } = renderHook(() => useEditorSettings())

    expect(result.current.settings).toEqual({
      sendMode: 'enter',
      tabMode: 'spaces',
      spaceCount: 8,
    })
    await waitFor(() =>
      expect(
        JSON.parse(
          window.localStorage.getItem(EDITOR_SETTINGS_STORAGE_KEY) ?? '{}',
        ),
      ).toEqual({ sendMode: 'enter', tabMode: 'spaces', spaceCount: 8 }),
    )
  })

  it('updates with normalization and falls back to defaults on reset', async () => {
    const { result } = renderHook(() => useEditorSettings())

    act(() => result.current.updateSettings({ sendMode: 'enter', spaceCount: 20 }))
    expect(result.current.settings).toEqual({
      sendMode: 'enter',
      tabMode: 'spaces',
      spaceCount: 8,
    })

    act(() => result.current.resetSettings())
    expect(result.current.settings).toEqual(DEFAULT_EDITOR_SETTINGS)
    await waitFor(() =>
      expect(
        JSON.parse(
          window.localStorage.getItem(EDITOR_SETTINGS_STORAGE_KEY) ?? '{}',
        ),
      ).toEqual(DEFAULT_EDITOR_SETTINGS),
    )
  })

  it('can run without persistence', () => {
    const { result } = renderHook(() =>
      useEditorSettings({ storage: null }),
    )
    act(() => result.current.updateSettings({ tabMode: 'tab' }))
    expect(result.current.settings.tabMode).toBe('tab')
    expect(
      window.localStorage.getItem(EDITOR_SETTINGS_STORAGE_KEY),
    ).toBeNull()
  })

  it('accepts settings changed by another tab', () => {
    const { result } = renderHook(() => useEditorSettings())

    act(() => {
      window.dispatchEvent(
        new StorageEvent('storage', {
          key: EDITOR_SETTINGS_STORAGE_KEY,
          newValue: JSON.stringify({
            send_mode: 'Enter',
            tab_mode: 'Tab',
            space_count: 2,
          }),
        }),
      )
    })

    expect(result.current.settings).toEqual({
      sendMode: 'enter',
      tabMode: 'tab',
      spaceCount: 2,
    })
  })
})
