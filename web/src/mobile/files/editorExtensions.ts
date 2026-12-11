/**
 * CodeMirror 6 的移动端配置。
 *
 * 只保留手机上用得到的能力：语法着色、行号、撤销重做、括号匹配与换行。
 * 补全、悬浮提示、代码镜头等智能功能全部关闭，减少体积与耗电。
 */

import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands'
import { bracketMatching, HighlightStyle, indentUnit, LanguageDescription, syntaxHighlighting } from '@codemirror/language'
import { languages } from '@codemirror/language-data'
import { Compartment, EditorState, Prec, type Extension } from '@codemirror/state'
import { EditorView, highlightActiveLine, keymap, lineNumbers } from '@codemirror/view'
import { tags as t } from '@lezer/highlight'

import { fileNameFromPath } from '@/features/files/paths'

/** 语言支持按需加载后放进这个隔间；换文件时重新配置。 */
export const languageCompartment = new Compartment()
/** 保存期间临时只读。 */
export const readOnlyCompartment = new Compartment()

/** 语法着色只输出类名，颜色在 `files.css` 里用设计令牌定义。 */
export const mobileHighlightStyle = HighlightStyle.define([
  { tag: [t.keyword, t.controlKeyword, t.moduleKeyword, t.operatorKeyword, t.modifier], class: 'm-tok-keyword' },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.labelName], class: 'm-tok-name' },
  { tag: [t.typeName, t.className, t.namespace, t.tagName, t.standard(t.tagName)], class: 'm-tok-type' },
  { tag: [t.string, t.special(t.string), t.regexp], class: 'm-tok-string' },
  { tag: [t.number, t.integer, t.float, t.bool, t.null, t.atom], class: 'm-tok-number' },
  { tag: [t.comment, t.lineComment, t.blockComment, t.docComment], class: 'm-tok-comment' },
  { tag: [t.operator, t.compareOperator, t.arithmeticOperator, t.logicOperator], class: 'm-tok-operator' },
  { tag: [t.propertyName, t.attributeName], class: 'm-tok-property' },
  { tag: [t.variableName, t.definition(t.variableName), t.self], class: 'm-tok-variable' },
  { tag: [t.heading, t.strong], class: 'm-tok-strong' },
  { tag: t.emphasis, class: 'm-tok-emphasis' },
  { tag: [t.link, t.url], class: 'm-tok-link' },
  { tag: [t.meta, t.processingInstruction], class: 'm-tok-meta' },
  { tag: t.invalid, class: 'm-tok-invalid' },
])

export function readOnlyExtension(readOnly: boolean): Extension {
  return [EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)]
}

export interface EditorCallbacks {
  onChange(value: string): void
  onSave(): void
  onFocusChange(focused: boolean): void
}

export function createEditorState(doc: string, callbacks: EditorCallbacks): EditorState {
  return EditorState.create({
    doc,
    extensions: [
      lineNumbers(),
      history(),
      bracketMatching(),
      highlightActiveLine(),
      EditorView.lineWrapping,
      EditorState.tabSize.of(4),
      indentUnit.of('    '),
      EditorView.contentAttributes.of({
        'aria-label': '文件编辑器',
        autocapitalize: 'off',
        autocorrect: 'off',
        spellcheck: 'false',
      }),
      keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
      Prec.highest(
        keymap.of([
          {
            key: 'Mod-s',
            run: () => {
              callbacks.onSave()
              return true
            },
          },
        ]),
      ),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          callbacks.onChange(update.state.doc.toString())
        }
        if (update.focusChanged) {
          callbacks.onFocusChange(update.view.hasFocus)
        }
      }),
      syntaxHighlighting(mobileHighlightStyle),
      languageCompartment.of([]),
      readOnlyCompartment.of(readOnlyExtension(false)),
    ],
  })
}

/** 根据文件名找到对应的语言描述；未知类型返回 `null`（纯文本）。 */
export function findLanguage(path: string): LanguageDescription | null {
  return LanguageDescription.matchFilename(languages, fileNameFromPath(path))
}

/** 加载语言支持；加载失败时退回纯文本，不影响编辑。 */
export async function loadLanguage(path: string): Promise<Extension> {
  const description = findLanguage(path)
  if (description === null) {
    return []
  }
  try {
    return await description.load()
  } catch {
    return []
  }
}
