import { describe, expect, it } from 'vitest'

import { detectLanguage } from './language'

describe('detectLanguage', () => {
  it('maps common extensions to Monaco language ids', () => {
    expect(detectLanguage('/src/App.tsx')).toBe('typescript')
    expect(detectLanguage('C:\\work\\main.rs')).toBe('rust')
    expect(detectLanguage('package.json')).toBe('json')
    expect(detectLanguage('styles.scss')).toBe('scss')
    expect(detectLanguage('README.md')).toBe('markdown')
  })

  it('recognizes extensionless file names', () => {
    expect(detectLanguage('/repo/Dockerfile')).toBe('dockerfile')
    expect(detectLanguage('C:\\repo\\Makefile')).toBe('makefile')
    expect(detectLanguage('Dockerfile.dev')).toBe('dockerfile')
    expect(detectLanguage('.gitignore')).toBe('plaintext')
    expect(detectLanguage('.env')).toBe('ini')
  })

  it('falls back to plaintext for unknown or missing extensions', () => {
    expect(detectLanguage('archive.unknown-ext')).toBe('plaintext')
    expect(detectLanguage('LICENSE')).toBe('plaintext')
    expect(detectLanguage('trailing.')).toBe('plaintext')
  })

  it('is case insensitive for extensions', () => {
    expect(detectLanguage('MAIN.PY')).toBe('python')
    expect(detectLanguage('index.HTML')).toBe('html')
  })
})
