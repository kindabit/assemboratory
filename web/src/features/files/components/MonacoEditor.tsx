import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState } from 'react'
import { AlertCircle } from 'lucide-react'
import type * as MonacoTypes from 'monaco-editor'

import { Button, Spinner } from '@/components/ui'
import { errorMessage } from '@/lib/errors'
import type { MonacoModule } from '../monaco/setup'

export interface MonacoFile {
  path: string
  content: string
  language: string
  /** 只有读取/重新读取时递增；保存不会改变它，避免重置光标与撤销栈。 */
  revision: number
}

export interface MonacoEditorHandle {
  getValue(): string | null
  focus(): void
}

interface MonacoEditorProps {
  file: MonacoFile | null
  readOnly?: boolean
  onChange?(value: string): void
  onSave?(): void
}

type Editor = MonacoTypes.editor.IStandaloneCodeEditor
type TextModel = MonacoTypes.editor.ITextModel
type Disposable = MonacoTypes.IDisposable

/** 与应用配色一致的编辑器主题；界面只有深色，不需要运行时切换。 */
const EDITOR_THEME = 'assemboratory-dark'

function defineTheme(monaco: MonacoModule): void {
  monaco.editor.defineTheme(EDITOR_THEME, {
    base: 'vs-dark',
    inherit: true,
    rules: [],
    colors: {
      'editor.background': '#0a0d12',
      'editor.foreground': '#e5eaf2',
      'editorGutter.background': '#0a0d12',
      'editorLineNumber.foreground': '#4a566a',
      'editorLineNumber.activeForeground': '#8c98ab',
      'editor.lineHighlightBackground': '#11161f',
      'editor.selectionBackground': '#2457b84d',
      'editor.inactiveSelectionBackground': '#2457b826',
      'editorCursor.foreground': '#a9c8ff',
      'editorWhitespace.foreground': '#2a3445',
      'editorIndentGuide.background1': '#1c232f',
      'scrollbarSlider.background': '#26304280',
      'scrollbarSlider.hoverBackground': '#33405aa0',
      'scrollbarSlider.activeBackground': '#3d4d6bc0',
    },
  })
}

function supportsLanguage(monaco: MonacoModule, language: string): boolean {
  return monaco.languages.getLanguages().some((item) => item.id === language)
}

/**
 * 单文件 Monaco 编辑器。
 *
 * 组件只保留一个 editor 和一个 model；切换文件时销毁旧 model，保存时通过
 * `readOnly` 禁止继续输入。Ctrl/Cmd+S 通过 Monaco 命令和上层全局快捷键共同兜底。
 */
export const MonacoEditor = forwardRef<MonacoEditorHandle, MonacoEditorProps>(function MonacoEditor({ file, readOnly = false, onChange, onSave }, ref) {
  const hostRef = useRef<HTMLDivElement | null>(null)
  const editorRef = useRef<Editor | null>(null)
  const monacoRef = useRef<MonacoModule | null>(null)
  const modelRef = useRef<TextModel | null>(null)
  const changeSubscriptionRef = useRef<Disposable | null>(null)
  const resizeObserverRef = useRef<ResizeObserver | null>(null)

  const onChangeRef = useRef(onChange)
  const onSaveRef = useRef(onSave)
  const readOnlyRef = useRef(readOnly)
  useEffect(() => {
    onChangeRef.current = onChange
  }, [onChange])
  useEffect(() => {
    onSaveRef.current = onSave
  }, [onSave])
  useEffect(() => {
    readOnlyRef.current = readOnly
  }, [readOnly])

  const [status, setStatus] = useState<'loading' | 'ready' | 'error'>('loading')
  const [loadError, setLoadError] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  const appliedRevisionRef = useRef(-1)
  // 只在第一次真正打开文件时加载 Monaco；仅浏览目录不会下载编辑器主体。
  const enabled = file !== null

  const applyFile = useCallback((next: MonacoFile | null) => {
    const editor = editorRef.current
    const monaco = monacoRef.current
    if (editor === null || monaco === null) {
      return
    }

    const previous = modelRef.current
    modelRef.current = null
    if (previous !== null) {
      editor.setModel(null)
      previous.dispose()
    }

    if (next === null) {
      return
    }

    const language = supportsLanguage(monaco, next.language) ? next.language : 'plaintext'
    const uri = monaco.Uri.parse(`inmemory://assemboratory/${encodeURIComponent(next.path)}`)
    const model = monaco.editor.createModel(next.content, language, uri)
    modelRef.current = model
    editor.setModel(model)
    editor.setScrollTop(0)
    editor.setScrollLeft(0)
    editor.setPosition({ lineNumber: 1, column: 1 })
  }, [])

  useEffect(() => {
    if (!enabled) {
      return
    }
    let cancelled = false
    let frame: number | null = null

    void import('../monaco/setup')
      .then(({ loadMonaco }) => loadMonaco())
      .then((monaco) => {
        const host = hostRef.current
        if (cancelled) {
          return
        }
        if (host === null) {
          setStatus('error')
          setLoadError('编辑器容器不可用。')
          return
        }

        defineTheme(monaco)
        const editor = monaco.editor.create(host, {
          model: null,
          theme: EDITOR_THEME,
          automaticLayout: false,
          readOnly: readOnlyRef.current,
          domReadOnly: readOnlyRef.current,
          ariaLabel: '文件编辑器',
          fontFamily: '"Cascadia Code", "SFMono-Regular", Consolas, "Courier New", monospace',
          fontSize: 13,
          lineHeight: 20,
          tabSize: 4,
          insertSpaces: true,
          minimap: { enabled: false },
          scrollBeyondLastLine: false,
          smoothScrolling: true,
          scrollbar: {
            verticalScrollbarSize: 10,
            horizontalScrollbarSize: 10,
          },
          padding: { top: 12, bottom: 12 },
          glyphMargin: false,
          lineNumbersMinChars: 3,
          renderWhitespace: 'selection',
          renderLineHighlight: 'line',
          cursorBlinking: 'smooth',
          cursorSmoothCaretAnimation: 'on',
          mouseWheelZoom: true,
          fixedOverflowWidgets: true,
          // 关闭补全、提示、悬浮、代码镜头等智能功能，只保留语法着色与查找。
          quickSuggestions: false,
          suggestOnTriggerCharacters: false,
          acceptSuggestionOnEnter: 'off',
          acceptSuggestionOnCommitCharacter: false,
          snippetSuggestions: 'none',
          wordBasedSuggestions: 'off',
          inlineSuggest: { enabled: false },
          parameterHints: { enabled: false },
          hover: { enabled: 'off' },
          links: false,
          colorDecorators: false,
          occurrencesHighlight: 'off',
          selectionHighlight: false,
          codeLens: false,
          lightbulb: { enabled: monaco.editor.ShowLightbulbIconMode.Off },
          inlayHints: { enabled: 'off' },
          formatOnType: false,
          formatOnPaste: false,
          stickyScroll: { enabled: false },
          suggest: { showWords: false, preview: false },
        })

        monacoRef.current = monaco
        editorRef.current = editor
        appliedRevisionRef.current = -1
        changeSubscriptionRef.current = editor.onDidChangeModelContent(() => {
          onChangeRef.current?.(editor.getValue())
        })

        editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => onSaveRef.current?.())

        if (typeof ResizeObserver !== 'undefined') {
          const observer = new ResizeObserver(() => editor.layout())
          observer.observe(host)
          resizeObserverRef.current = observer
        }

        frame = requestAnimationFrame(() => {
          if (!cancelled) {
            editor.layout()
          }
        })

        setStatus('ready')
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setLoadError(errorMessage(error))
          setStatus('error')
        }
      })

    return () => {
      cancelled = true
      if (frame !== null) {
        cancelAnimationFrame(frame)
      }
      changeSubscriptionRef.current?.dispose()
      changeSubscriptionRef.current = null
      resizeObserverRef.current?.disconnect()
      resizeObserverRef.current = null

      const previous = modelRef.current
      modelRef.current = null
      if (previous !== null) {
        editorRef.current?.setModel(null)
        previous.dispose()
      }
      editorRef.current?.dispose()
      editorRef.current = null
      monacoRef.current = null
    }
  }, [attempt, enabled])

  useEffect(() => {
    if (status !== 'ready') {
      return
    }
    const revision = file?.revision ?? -1
    if (appliedRevisionRef.current === revision) {
      return
    }
    appliedRevisionRef.current = revision
    applyFile(file)
  }, [applyFile, file, status])

  useEffect(() => {
    const editor = editorRef.current
    if (editor === null) {
      return
    }
    editor.updateOptions({ readOnly, domReadOnly: readOnly })
  }, [readOnly, status])

  useImperativeHandle(
    ref,
    () => ({
      getValue: () => editorRef.current?.getValue() ?? null,
      focus: () => editorRef.current?.focus(),
    }),
    [],
  )

  return (
    <div className="files-monaco-shell">
      <div ref={hostRef} className="files-monaco-host" />
      {status === 'loading' ? (
        <div className="files-editor-overlay" aria-live="polite">
          <Spinner />
          <span>正在加载 Monaco 编辑器…</span>
        </div>
      ) : null}
      {status === 'error' ? (
        <div className="files-editor-overlay files-editor-overlay-error" role="alert">
          <AlertCircle aria-hidden="true" />
          <strong>Monaco 加载失败</strong>
          <span>{loadError ?? '未知错误'}</span>
          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              setStatus('loading')
              setLoadError(null)
              setAttempt((value) => value + 1)
            }}
          >
            重试
          </Button>
        </div>
      ) : null}
    </div>
  )
})
