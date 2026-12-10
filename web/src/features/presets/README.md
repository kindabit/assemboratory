# Presets feature

负责 Agent Preset 的列表、新建、编辑、删除，以及可复用的 Provider/模型/网络参数表单。

所有对话框都通过 `open` / `onOpenChange` 受控，父组件负责决定何时渲染；组件不会操作全局 modal。列表和表单的数据读取统一走 `useAsyncResource`。

## 组件

### `PresetListDialog`

```ts
interface PresetListDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** 创建/编辑/删除成功后触发，便于父组件刷新“创建 Agent”的预设列表。 */
  onChanged?: () => void
}
```

- 打开时并行请求 `listPresets()` 和 `listProviders()`。
- 列表、加载、错误重试、空状态齐全；删除使用行内二次确认。
- 新建/编辑时在内部打开 `PresetFormDialog`；Provider 元数据加载成功后会传给表单，避免重复请求。

### `PresetFormDialog`

```ts
interface PresetFormDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** `null` / 省略表示新建，传入对象表示编辑。 */
  preset?: AgentPreset | null
  /** 可选的已加载 Provider 列表；省略时组件自行调用 listProviders()。 */
  providers?: readonly Provider[]
  onSaved?: (preset: AgentPreset) => void
}
```

- 编辑时名称不可修改（后端以名称为主键），API Key 留空会传 `key: null` 保留原值。
- 新建时必须填写 API Key。
- 保存中禁用表单并显示 spinner；失败保留草稿并展示错误。
- Provider / Model / 接口格式 / 推理强度联动由 `providerConfiguration.ts` 中的纯函数完成。
- 网络超时、三类重试次数、缓存保活间隔与最小上下文全部受控。

### `ProviderConfigurationFields`

供 Preset 和 Agent 配置共用的受控字段组。

```ts
interface ProviderConfigurationFieldsProps {
  providers: readonly Provider[]
  value: ProviderConfigurationDraft
  onChange: (value: ProviderConfigurationDraft) => void
  errors?: ProviderConfigurationErrors
  disabled?: boolean
  className?: string
}
```

设计要点：

- **受控**：只读 `value`，任何修改都通过 `onChange` 返回新的完整草稿，不在内部保存业务状态，也不自动补齐选择。
- **数字字段用字符串**：`ProviderConfigurationDraft` 里的超时、重试、缓存保活字段都是字符串，允许用户清空、输入负号或暂时输入非法值；提交前统一走 `parseProviderConfiguration()`。
- **联动**：`applyProviderSelection()` 切换 Provider 时选择第一个模型并修正格式/推理强度；`applyModelSelection()` 在合法时保留当前值，否则回落到模型支持的第一项。
- **补齐**：Provider 列表到达但草稿为空时，由调用方用 `completeProviderConfigurationDraft()` 补齐（返回新的草稿，原草稿完整时原样返回），避免表单卡在无法提交的空选择。
- **错误定位**：`parseProviderConfiguration()` 返回 `ProviderConfigurationErrors`，每个字段下方直接展示对应错误。

Agent 配置复用示例：

```tsx
const [draft, setDraft] = useState(() => providerConfigurationToDraft(agent))

<ProviderConfigurationFields providers={providers} value={draft} onChange={setDraft} />

// 提交前
const parsed = parseProviderConfiguration(draft, providers)
if (!parsed.ok) {
  setErrors(parsed.errors)
  return
}
await configAgent(agent.id, { ...parsed.value, key, autoMode })
```

## 纯函数与测试

- `providerConfiguration.ts`：草稿转换、Provider/Model 联动、字段校验（超时 > 0，缓存保活 ≥ 0，重试允许负数）。
- `cacheHeartbeat.ts`：绝对截止时间/剩余小时数换算，以及“未修改输入时保留原截止时间”的保存逻辑。
- 测试：`providerConfiguration.test.ts` 与 `cacheHeartbeat.test.ts` 覆盖默认值、联动、校验边界和缓存保活纯函数；`PresetDialogs.test.tsx` 覆盖列表与表单交互。

运行：`npm test -- src/features/presets`
