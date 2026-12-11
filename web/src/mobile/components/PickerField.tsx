import { useId, useState, type ReactNode } from 'react'
import { Check, ChevronRight } from 'lucide-react'

import { BottomSheet } from './BottomSheet'
import '../styles/forms.css'

export interface PickerOption {
  value: string
  label: string
  description?: string
}

export interface PickerFieldProps {
  label: string
  /** 当前值；不在 `options` 里时按“不可用”显示。 */
  value: string
  options: readonly PickerOption[]
  onChange(value: string): void
  /** 没有可选项时按钮上显示的文字。 */
  emptyText?: string
  /** 选中项没有说明时显示的提示。 */
  hint?: ReactNode
  /** 没有可选项时显示的提示。 */
  emptyHint?: ReactNode
  error?: string
  disabled?: boolean
}

/**
 * 单选字段：按钮显示当前值，点按后在底部面板里选择。
 *
 * 比原生下拉框更适合手机：选项多时可以滚动，说明文字有地方放，样式与界面一致。
 */
export function PickerField({ label, value, options, onChange, emptyText = '没有可选项', hint, emptyHint, error, disabled = false }: PickerFieldProps) {
  const [open, setOpen] = useState(false)
  const labelId = useId()
  const valueId = `${labelId}-value`
  const messageId = `${labelId}-message`
  const selected = options.find((option) => option.value === value)
  const empty = options.length === 0
  const display = selected?.label ?? (empty ? emptyText : value === '' ? '请选择' : `${value}（不可用）`)
  // 说明文字显示在选择行内部；这里只额外显示校验错误。
  const description = empty ? emptyHint : (selected?.description ?? hint)

  return (
    <div className="m-field">
      <span className="m-field__label" id={labelId}>
        {label}
      </span>
      <button
        type="button"
        className="m-pick"
        disabled={disabled || empty}
        aria-haspopup="dialog"
        aria-labelledby={`${labelId} ${valueId}`}
        aria-describedby={error ? messageId : undefined}
        onClick={() => setOpen(true)}
      >
        <span className="m-pick__copy">
          <strong id={valueId}>{display}</strong>
          {description ? <small>{description}</small> : null}
        </span>
        <ChevronRight aria-hidden="true" />
      </button>
      {error ? (
        <p id={messageId} className="m-field__message m-field__message--error">
          {error}
        </p>
      ) : null}

      <BottomSheet open={open} onOpenChange={setOpen} title={label}>
        <ul className="m-sheet-list" role="radiogroup" aria-label={label}>
          {options.map((option) => {
            const checked = option.value === value
            return (
              <li key={option.value}>
                <button
                  type="button"
                  role="radio"
                  aria-checked={checked}
                  className="m-sheet-option"
                  onClick={() => {
                    onChange(option.value)
                    setOpen(false)
                  }}
                >
                  <span className="m-sheet-option__copy">
                    <strong>{option.label}</strong>
                    {option.description ? <small>{option.description}</small> : null}
                  </span>
                  {checked ? <Check aria-hidden="true" /> : null}
                </button>
              </li>
            )
          })}
        </ul>
      </BottomSheet>
    </div>
  )
}
