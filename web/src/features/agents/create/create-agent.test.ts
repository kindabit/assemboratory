import { describe, expect, it } from 'vitest'
import { validateCreateAgent } from './create-agent'

describe('create agent validation', () => {
  it('requires a name, a preset and a cwd', () => {
    expect(validateCreateAgent({ name: '  ', preset: 'p', cwd: 'C:\\' })).toBe('请填写 Agent 名称。')
    expect(validateCreateAgent({ name: 'a', preset: '', cwd: 'C:\\' })).toBe('请选择一个 Agent 预设。')
    expect(validateCreateAgent({ name: 'a', preset: 'p', cwd: null })).toBe('必须选择一个工作目录。')
    expect(validateCreateAgent({ name: ' a ', preset: 'p', cwd: 'C:\\' })).toBeNull()
  })
})
