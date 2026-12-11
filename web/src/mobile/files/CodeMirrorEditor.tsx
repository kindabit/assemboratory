import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from 'react'
import { indentMore, redo, undo } from '@codemirror/commands'
import { getIndentUnit, indentString } from '@codemirror/language'
import { EditorView } from '@codemirror/view'
import { Redo2, Undo2 } from 'lucide-react'

import { createEditorState, languageCompartment, loadLanguage, readOnlyCompartment, readOnlyExtension } from './editorExtensions'

export interface CodeMirrorFile {
  path: string
  content: string
  /** 只有读取或重新读取时递增；保存不会改变它，避免重置光标与撤销栈。 */
  revision: number
}

export interface CodeMirrorHandle {
  getValue(): string | null
  focus(): void
}

interface CodeMirrorEditorProps {
  file: CodeMirrorFile | null
  readOnly?: boolean
  onChange(value: string): void
  onSave(): void
}

/** 光标处插入一级缩进；有选区时整段增加缩进。 */
function insertIndent(view: EditorView): boolean {
  const { state } = view
  if (state.selection.ranges.some((range) => !range.empty)) {
    return indentMore(view)
  }
  view.dispatch(state.replaceSelection(indentString(state, getIndentUnit(state))), { scrollIntoView: true, userEvent: 'input' })
  return true
}

/**
 * 单文件 CodeMirror 编辑器。
 *
 * 编辑器实例只创建一次；读取或重新读取文件时整体替换状态（文档、撤销栈、光标一起重置），
 * 保存只更新上层的 hash，不会打断正在输入的内容。
 */
export const CodeMirrorEditor = forwardRef<CodeMirrorHandle, CodeMirrorEditorProps>(function CodeMirrorEditor({ file, readOnly = false, onChange, onSave }, ref) {
  const hostRef = useRef<HTMLDivElement>(null)
  const viewRef = useRef<EditorView | null>(null)
  const onChangeRef = useRef(onChange)
  const onSaveRef = useRef(onSave)
  const appliedRevisionRef = useRef(-1)
  const [focused, setFocused] = useState(false)

  useEffect(() => {
    onChangeRef.current = onChange
  }, [onChange])
  useEffect(() => {
    onSaveRef.current = onSave
  }, [onSave])

  useEffect(() => {
    const host = hostRef.current
    if (host === null) {
      return
    }
    const view = new EditorView({
      state: createEditorState('', {
        onChange: (value) => onChangeRef.current(value),
        onSave: () => onSaveRef.current(),
        onFocusChange: setFocused,
      }),
      parent: host,
    })
    viewRef.current = view
    return () => {
      view.destroy()
      viewRef.current = null
    }
  }, [])

  useEffect(() => {
    const view = viewRef.current
    if (view === null || file === null || appliedRevisionRef.current === file.revision) {
      return
    }
    appliedRevisionRef.current = file.revision
    view.setState(
      createEditorState(file.content, {
        onChange: (value) => onChangeRef.current(value),
        onSave: () => onSaveRef.current(),
        onFocusChange: setFocused,
      }),
    )
    let cancelled = false
    void loadLanguage(file.path).then((support) => {
      if (!cancelled && viewRef.current === view) {
        view.dispatch({ effects: languageCompartment.reconfigure(support) })
      }
    })
    return () => {
      cancelled = true
    }
  }, [file])

  useEffect(() => {
    viewRef.current?.dispatch({ effects: readOnlyCompartment.reconfigure(readOnlyExtension(readOnly)) })
  }, [readOnly])

  useImperativeHandle(
    ref,
    () => ({
      getValue: () => viewRef.current?.state.doc.toString() ?? null,
      focus: () => viewRef.current?.focus(),
    }),
    [],
  )

  // 辅助按键栏只在聚焦（软键盘弹出）时出现，贴着键盘上沿。
  const run = (command: (view: EditorView) => boolean) => {
    const view = viewRef.current
    if (view === null) {
      return
    }
    command(view)
    view.focus()
  }
  const keepFocus = (event: { preventDefault(): void }) => event.preventDefault()

  return (
    <>
      <div className="m-editor__host" ref={hostRef} />
      {focused ? (
        <div className="m-editor-bar" role="toolbar" aria-label="编辑辅助">
          <button type="button" className="m-key" tabIndex={-1} onPointerDown={keepFocus} onMouseDown={keepFocus} onClick={() => run(insertIndent)}>
            Tab
          </button>
          <button type="button" className="m-key" tabIndex={-1} aria-label="撤销" onPointerDown={keepFocus} onMouseDown={keepFocus} onClick={() => run(undo)}>
            <Undo2 aria-hidden="true" />
          </button>
          <button type="button" className="m-key" tabIndex={-1} aria-label="重做" onPointerDown={keepFocus} onMouseDown={keepFocus} onClick={() => run(redo)}>
            <Redo2 aria-hidden="true" />
          </button>
        </div>
      ) : null}
    </>
  )
})
