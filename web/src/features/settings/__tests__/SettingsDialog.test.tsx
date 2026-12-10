import { beforeAll, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'

import { SettingsDialog } from '../SettingsDialog'
import { DEFAULT_EDITOR_SETTINGS } from '../editorSettings'

beforeAll(() => {
  // Radix RadioGroup 依赖 ResizeObserver；jsdom 没有实现。
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
})

function renderDialog(overrides: { open?: boolean } = {}) {
  const onChange = vi.fn()
  const onOpenChange = vi.fn()
  const result = render(
    <SettingsDialog
      open={overrides.open ?? true}
      onOpenChange={onOpenChange}
      settings={DEFAULT_EDITOR_SETTINGS}
      onChange={onChange}
    />,
  )
  return { ...result, onChange, onOpenChange }
}

describe('SettingsDialog', () => {
  it('submits the selected send mode and closes', () => {
    const { onChange, onOpenChange } = renderDialog()

    fireEvent.click(screen.getByRole('radio', { name: /^Enter 发送/ }))
    fireEvent.click(screen.getByRole('button', { name: '保存设置' }))

    expect(onChange).toHaveBeenCalledExactlyOnceWith({
      sendMode: 'enter',
      tabMode: 'spaces',
      spaceCount: 4,
    })
    expect(onOpenChange).toHaveBeenCalledExactlyOnceWith(false)
  })

  it('clamps the space count before saving', () => {
    const { onChange } = renderDialog()

    fireEvent.change(screen.getByLabelText('空格数量'), {
      target: { value: '99' },
    })
    fireEvent.click(screen.getByRole('button', { name: '保存设置' }))

    expect(onChange).toHaveBeenCalledWith({
      sendMode: 'ctrl-enter',
      tabMode: 'spaces',
      spaceCount: 8,
    })
  })

  it('disables the space count while using a real tab and explains IME behavior', () => {
    renderDialog()

    fireEvent.click(screen.getByRole('radio', { name: /制表符/ }))
    expect(screen.getByLabelText('空格数量')).toBeDisabled()
    expect(
      screen.getByText(/候选词确认期间按 Enter 只会确认候选词/),
    ).toBeInTheDocument()
  })

  it('cancels without applying changes', () => {
    const { onChange, onOpenChange } = renderDialog()

    fireEvent.click(screen.getByRole('radio', { name: /^Enter 发送/ }))
    fireEvent.click(screen.getByRole('button', { name: '取消' }))

    expect(onChange).not.toHaveBeenCalled()
    expect(onOpenChange).toHaveBeenCalledExactlyOnceWith(false)
  })

  it('starts from the latest settings each time it is reopened', () => {
    const onOpenChange = vi.fn()
    const { rerender } = render(
      <SettingsDialog
        open
        onOpenChange={onOpenChange}
        settings={DEFAULT_EDITOR_SETTINGS}
        onChange={vi.fn()}
      />,
    )

    fireEvent.click(screen.getByRole('radio', { name: /^Enter 发送/ }))
    rerender(
      <SettingsDialog
        open={false}
        onOpenChange={onOpenChange}
        settings={DEFAULT_EDITOR_SETTINGS}
        onChange={vi.fn()}
      />,
    )
    rerender(
      <SettingsDialog
        open
        onOpenChange={onOpenChange}
        settings={DEFAULT_EDITOR_SETTINGS}
        onChange={vi.fn()}
      />,
    )

    expect(screen.getByRole('radio', { name: /Ctrl/ })).toBeChecked()
  })
})
