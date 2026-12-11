# conversation/composer

受控消息编辑器。文本和待发送附件由组件内部维护，真正的消息 API 由 `onSubmit` 交给父容器。

## Props

```ts
interface ComposerProps {
  agent: Agent
  providers: readonly Provider[]
  settings: EditorSettings
  disabled?: boolean
  onSubmit: (submission: ComposerSubmission) => Promise<void>
}

interface ComposerSubmission {
  text: string
  attachments: PendingAttachment[]
}

interface EditorSettings {
  sendMode: 'ctrl-enter' | 'enter'
  tabMode: 'spaces' | 'tab'
  spaceCount: number // 归一化到 1..8
}
```

`Agent` / `Provider` 来自 `@/types/contract`；`EditorSettings`、`normalizeEditorSettings`、
`editorSendIntent`、`sendModeHint`、`tabModeHint` 和 IME 判定直接来自 `@/features/settings`；
附件相关来自 `@/features/media`。

## 行为

- 默认 `sendMode: 'ctrl-enter'`：Enter 换行，Ctrl/Cmd + Enter 发送。
- `sendMode: 'enter'`：Enter 发送，Shift + Enter 换行。
- IME composing 期间不发送，也不拦截 Tab。
- Tab：`tabMode: 'tab'` 插入原始制表符；`tabMode: 'spaces'` 插入 `spaceCount` 个空格，并保持光标位置。
- 文本/媒体粘贴：有文件附件时交给 `usePendingAttachments` 校验；剪贴板只有文件时阻止默认二进制插入，有文本时保留正常文本粘贴。
- 文件选择：`<input type="file" multiple>` 的 `accept` 来自模型媒体能力。
- 发送中、图片 WebP 预览生成中、`disabled` 或文本为空时禁止发送。
- 发送成功：清空文本与附件并释放 Object URL，焦点回到输入框。
- 发送失败：保留文本与附件，在 `role="alert"` 区域显示错误。
- 附件 chip 支持预览（Dialog + 临时 Object URL）和删除。
- 不直接调用 message API；父容器在 `onSubmit` 中上传并 resolve/reject。可直接把 `submission.attachments` 映射为 `api.messageAgent` 的 `PendingAttachmentPayload`：`{ media: attachment.media, mediaName: attachment.file.name, preview: attachment.preview ?? undefined }`。

## 样式

`composer.css` 只使用设计令牌。

## 测试

```bash
cd web
pnpm exec vitest run src/features/media src/features/conversation/composer
pnpm run typecheck
```

测试覆盖纯函数（模态校验、预览重试计划、字节格式化、MediaList 渲染）与关键交互（发送快捷键、Enter 模式、Tab 缩进、IME、成功清空、失败保留、附件类型校验、预览生成中禁用发送）。
