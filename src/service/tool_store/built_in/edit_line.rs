use std::{borrow::Cow, io::ErrorKind, path::Path, sync::Arc};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        Interaction, InteractionError, InteractionResult, PreflightError, RawToolResult,
        ToolDefinition, ToolExecOutcome, ToolExecResult, rejected_by_approval, resolve_agent_path,
        text_error, text_result,
    },
};

const APPROVAL_PREVIEW_CHARS: usize = 4000;

pub fn edit_line() -> ToolDefinition {
    ToolDefinition {
        name: "edit_line".to_owned(),
        description: include_str!("./edit_line.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要编辑的文件的相对路径或绝对路径"
                },
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "description": "要执行的行编辑，行号都基于本次工具调用之前的文件内容",
                    "items": {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["replace", "insert", "delete"],
                                "description": "行编辑的类型"
                            },
                            "range": {
                                "description": "replace 和 delete 为单个行号或 [开始行号, 结束行号]；insert 为单个行号，表示插入到该行之前",
                                "oneOf": [
                                    {
                                        "type": "integer",
                                        "minimum": 1
                                    },
                                    {
                                        "type": "array",
                                        "items": {
                                            "type": "integer",
                                            "minimum": 1
                                        },
                                        "minItems": 2,
                                        "maxItems": 2
                                    }
                                ]
                            },
                            "lines": {
                                "type": "array",
                                "items": {
                                    "type": "string"
                                },
                                "description": "replace 的新行，可以为空数组表示删除；insert 的新行，不能为空"
                            }
                        },
                        "required": ["type", "range"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["path", "edits"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact,
        approval_path: Some(approval_path),
        preflight,
    }
}

struct EditLineParameters {
    path: String,
    edits: Vec<LineEdit>,
}

enum LineEdit {
    Replace {
        range: LineRange,
        lines: Vec<String>,
    },
    Insert {
        line: usize,
        lines: Vec<String>,
    },
    Delete {
        range: LineRange,
    },
}

#[derive(Clone, Copy)]
struct LineRange {
    start: usize,
    end: usize,
}

impl LineRange {
    fn single(line: usize) -> Self {
        Self {
            start: line,
            end: line,
        }
    }
}

impl LineEdit {
    fn range(&self) -> LineRange {
        match self {
            LineEdit::Replace { range, .. } | LineEdit::Delete { range } => *range,
            LineEdit::Insert { line, .. } => LineRange::single(*line),
        }
    }

    fn new_line_count(&self) -> usize {
        match self {
            LineEdit::Replace { lines, .. } | LineEdit::Insert { lines, .. } => lines.len(),
            LineEdit::Delete { .. } => 0,
        }
    }
}

fn parse_parameters(parameters: &Value) -> Result<EditLineParameters, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "path" | "edits"))
    {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }

    let path = match parameters.get("path") {
        Some(Value::String(path)) if !path.is_empty() => path.clone(),
        _ => return Err("参数 path 非法，path 必须是非空字符串".to_owned()),
    };
    let edits = match parameters.get("edits") {
        Some(Value::Array(edits)) if !edits.is_empty() => edits,
        _ => return Err("参数 edits 非法，edits 必须是至少包含一个行编辑的数组".to_owned()),
    };
    let edits = edits
        .iter()
        .enumerate()
        .map(|(index, edit)| parse_edit(index, edit))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(EditLineParameters { path, edits })
}

/// edit_line 根据自己的参数 schema 提取审批路径。
fn approval_path(parameters: &Value) -> Option<&Path> {
    parameters.get("path")?.as_str().map(Path::new)
}

fn parse_edit(index: usize, edit: &Value) -> Result<LineEdit, String> {
    let Some(edit) = edit.as_object() else {
        return Err(format!(
            "参数 edits[{index}] 非法，每个行编辑必须是 JSON 对象"
        ));
    };
    if let Some(name) = edit
        .keys()
        .find(|name| !matches!(name.as_str(), "type" | "range" | "lines"))
    {
        return Err(format!("参数 edits[{index}].{name} 非法，不支持该参数"));
    }

    let edit_type = match edit.get("type") {
        Some(Value::String(edit_type)) => edit_type.as_str(),
        _ => {
            return Err(format!(
                "参数 edits[{index}].type 非法，type 必须是 replace、insert 或 delete"
            ));
        }
    };
    match edit_type {
        "replace" => {
            let range = parse_replace_or_delete_range(edit.get("range"), index)?;
            let lines = parse_lines(edit.get("lines"), index, true)?;
            Ok(LineEdit::Replace { range, lines })
        }
        "insert" => {
            let line = parse_insert_line(edit.get("range"), index)?;
            let lines = parse_lines(edit.get("lines"), index, false)?;
            Ok(LineEdit::Insert { line, lines })
        }
        "delete" => {
            let range = parse_replace_or_delete_range(edit.get("range"), index)?;
            if edit.contains_key("lines") {
                return Err(format!(
                    "参数 edits[{index}].lines 非法，delete 编辑不支持 lines"
                ));
            }
            Ok(LineEdit::Delete { range })
        }
        _ => Err(format!(
            "参数 edits[{index}].type 非法，type 必须是 replace、insert 或 delete"
        )),
    }
}

fn parse_replace_or_delete_range(value: Option<&Value>, index: usize) -> Result<LineRange, String> {
    let parameter = format!("edits[{index}].range");
    match value {
        Some(value @ Value::Number(_)) => {
            Ok(LineRange::single(parse_line_number(value, &parameter)?))
        }
        Some(Value::Array(items)) => {
            if items.len() != 2 {
                return Err(format!(
                    "参数 {parameter} 非法，range 数组必须恰好包含开始行号和结束行号"
                ));
            }
            let start = parse_line_number(&items[0], &parameter)?;
            let end = parse_line_number(&items[1], &parameter)?;
            if start > end {
                return Err(format!("参数 {parameter} 非法，开始行号不能大于结束行号"));
            }
            Ok(LineRange { start, end })
        }
        Some(_) => Err(format!(
            "参数 {parameter} 非法，range 必须是单个行号或 [开始行号, 结束行号]"
        )),
        None => Err(format!("参数 {parameter} 非法，range 是必填参数")),
    }
}

fn parse_insert_line(value: Option<&Value>, index: usize) -> Result<usize, String> {
    let parameter = format!("edits[{index}].range");
    match value {
        Some(value @ Value::Number(_)) => parse_line_number(value, &parameter),
        Some(_) => Err(format!(
            "参数 {parameter} 非法，insert 编辑的 range 必须是单个行号"
        )),
        None => Err(format!("参数 {parameter} 非法，range 是必填参数")),
    }
}

fn parse_line_number(value: &Value, parameter: &str) -> Result<usize, String> {
    let Some(line) = value.as_u64().filter(|line| *line > 0) else {
        return Err(format!("参数 {parameter} 非法，行号必须是自然数"));
    };
    usize::try_from(line).map_err(|_| format!("参数 {parameter} 非法，行号超出支持范围"))
}

fn parse_lines(
    value: Option<&Value>,
    index: usize,
    allow_empty: bool,
) -> Result<Vec<String>, String> {
    let parameter = format!("edits[{index}].lines");
    let Some(Value::Array(lines)) = value else {
        return Err(format!("参数 {parameter} 非法，lines 必须是字符串数组"));
    };
    if !allow_empty && lines.is_empty() {
        return Err(format!(
            "参数 {parameter} 非法，insert 编辑的 lines 不能为空"
        ));
    }

    let mut parsed = Vec::with_capacity(lines.len());
    for (line_index, line) in lines.iter().enumerate() {
        let Some(line) = line.as_str() else {
            return Err(format!(
                "参数 {parameter}[{line_index}] 非法，行内容必须是字符串"
            ));
        };
        if line.contains(['\n', '\r']) {
            return Err(format!(
                "参数 {parameter}[{line_index}] 非法，行内容不能包含换行符"
            ));
        }
        parsed.push(line.to_owned());
    }
    Ok(parsed)
}

/// edit_line 调用需要真实用户审批；参数非法时不发起审批，直接报错
fn interact(
    _system: System,
    _agent_id: String,
    parameters: &Value,
) -> Result<Interaction, InteractionError> {
    let parameters =
        parse_parameters(parameters).map_err(|error| InteractionError::InvalidParameter {
            name: "edit_line".to_owned(),
            error,
        })?;
    Ok(Interaction::Approval {
        message: approval_message(&parameters),
    })
}

fn approval_message(parameters: &EditLineParameters) -> String {
    let mut message = format!(
        "编辑文件：{}\n共 {} 个编辑",
        parameters.path,
        parameters.edits.len()
    );
    for (index, edit) in parameters.edits.iter().enumerate() {
        message.push_str(&format!("\n\n{}. ", index + 1));
        match edit {
            LineEdit::Replace { range, lines } => {
                message.push_str(&format!("替换第 {} 行", format_range(*range)));
                if lines.is_empty() {
                    message.push_str("：删除这些行");
                } else {
                    message.push_str("为：\n");
                    message.push_str(&preview_lines(lines));
                }
            }
            LineEdit::Insert { line, lines } => {
                message.push_str(&format!("在第 {line} 行之前插入：\n"));
                message.push_str(&preview_lines(lines));
            }
            LineEdit::Delete { range } => {
                message.push_str(&format!("删除第 {} 行", format_range(*range)));
            }
        }
    }
    truncate_preview(message)
}

fn format_range(range: LineRange) -> String {
    if range.start == range.end {
        range.start.to_string()
    } else {
        format!("{}-{}", range.start, range.end)
    }
}

fn preview_lines(lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn truncate_preview(message: String) -> String {
    if message.chars().count() <= APPROVAL_PREVIEW_CHARS {
        return message;
    }
    let truncated: String = message.chars().take(APPROVAL_PREVIEW_CHARS).collect();
    format!("{truncated}\n……（内容过长，已截断）")
}

/// 审批被拒绝时返回被拒绝的结果，工具不会被执行
fn preflight(
    _system: System,
    _agent_id: String,
    parameters: &Value,
    interaction_result: InteractionResult,
) -> Result<Option<RawToolResult>, PreflightError> {
    let InteractionResult::Approval {
        is_approved,
        reject_reason,
    } = interaction_result
    else {
        // 合法参数只会发起审批交互，审批结果以外的交互结果说明交互与工具不匹配
        return Err(PreflightError::ResultVariantMismatch {
            name: "edit_line".to_owned(),
        });
    };
    Ok(rejected_by_approval(
        "edit_line",
        parameters,
        is_approved,
        reject_reason,
    ))
}

fn exec(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(exec_async_with_agent(
        system, agent_id, parameters, cancel,
    )))
}

async fn exec_async_with_agent(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    let parameters = match parse_parameters(&parameters) {
        Ok(parameters) => parameters,
        Err(error) => return text_error(error),
    };
    let path = match resolve_agent_path(&system, &agent_id, Some(Path::new(&parameters.path))).await
    {
        Ok(path) => path,
        Err(error) => return text_error(error),
    };

    let metadata = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::metadata(&path) => match result {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return text_error(format!("文件{}不存在", parameters.path));
            }
            Err(error) => {
                return text_error(format!("读取文件{}的元数据失败：{error}", parameters.path));
            }
        }
    };
    if metadata.is_dir() {
        return text_error(format!("路径{}是目录，不是文件", parameters.path));
    }
    if !metadata.is_file() {
        return text_error(format!("路径{}不是普通文件，无法编辑", parameters.path));
    }

    let content = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::read_to_string(&path) => match result {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                return text_error(format!(
                    "文件{}不是有效的 UTF-8 文本，无法编辑",
                    parameters.path
                ));
            }
            Err(error) => return text_error(format!("读取文件{}失败：{error}", parameters.path)),
        }
    };
    if cancel.is_cancelled() {
        return None;
    }

    // BOM 不参与行编辑，写回时再补上。
    let (has_bom, content) = match content.strip_prefix('\u{feff}') {
        Some(content) => (true, content.to_owned()),
        None => (false, content),
    };
    let source = split_lines(&content);
    if source.is_empty() {
        return text_error(format!(
            "文件{}为空，无法进行行编辑；请使用 write 工具写入内容",
            parameters.path
        ));
    }
    if let Err(error) = validate_edits(&parameters.edits, source.len()) {
        return text_error(error);
    }

    let (output, applied) = apply_edits(&source, &parameters.edits);
    if cancel.is_cancelled() {
        return None;
    }

    let mut final_content = String::with_capacity(content.len() + usize::from(has_bom) * 3);
    if has_bom {
        final_content.push('\u{feff}');
    }
    for line in &output {
        final_content.push_str(&line.content);
        final_content.push_str(line.ending);
    }

    if let Err(error) = tokio::fs::write(&path, final_content.as_bytes()).await {
        return text_error(format!("写入文件{}失败：{error}", parameters.path));
    }
    text_result(render_edit_output(&output, &applied))
}

/// 一行原始文本及其换行符；最后一行可以没有换行符
struct Line<'a> {
    content: &'a str,
    ending: &'a str,
}

fn split_lines(content: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut rest = content;
    while let Some(index) = rest.find('\n') {
        let (line, after) = rest.split_at(index + 1);
        let line = line
            .strip_suffix('\n')
            .expect("the line ends with a newline");
        let (content, ending) = match line.strip_suffix('\r') {
            Some(content) => (content, "\r\n"),
            None => (line, "\n"),
        };
        lines.push(Line { content, ending });
        rest = after;
    }
    if !rest.is_empty() {
        lines.push(Line {
            content: rest,
            ending: "",
        });
    }
    lines
}

fn validate_edits(edits: &[LineEdit], line_count: usize) -> Result<(), String> {
    for (index, edit) in edits.iter().enumerate() {
        let range = edit.range();
        if range.start > line_count || range.end > line_count {
            return Err(format!(
                "参数 edits[{index}].range 非法，行号超出文件范围；文件共 {line_count} 行"
            ));
        }
    }

    let mut ranges: Vec<(usize, usize, usize)> = edits
        .iter()
        .enumerate()
        .map(|(index, edit)| {
            let range = edit.range();
            (range.start, range.end, index)
        })
        .collect();
    ranges.sort_by_key(|&(start, end, _)| (start, end));
    for pair in ranges.windows(2) {
        if pair[1].0 <= pair[0].1 {
            return Err(format!(
                "参数 edits 非法，edits[{}] 与 edits[{}] 的行号重叠",
                pair[0].2, pair[1].2
            ));
        }
    }
    Ok(())
}

struct FinalLine<'a> {
    content: Cow<'a, str>,
    ending: &'a str,
}

impl<'a> FinalLine<'a> {
    fn from_source(line: &Line<'a>) -> Self {
        Self {
            content: Cow::Borrowed(line.content),
            ending: line.ending,
        }
    }
}

#[derive(Clone)]
struct AppliedEdit {
    /// 编辑后的区域第一行的行号，1-based；删除没有内容的编辑表示被删除区域之后那一行的行号
    output_start: usize,
    /// 编辑后的区域行数
    output_len: usize,
}

fn apply_edits<'a>(
    source: &[Line<'a>],
    edits: &'a [LineEdit],
) -> (Vec<FinalLine<'a>>, Vec<AppliedEdit>) {
    let mut order: Vec<usize> = (0..edits.len()).collect();
    order.sort_by_key(|&index| edits[index].range().start);

    let mut output = Vec::with_capacity(source.len());
    let mut applied = vec![
        AppliedEdit {
            output_start: 0,
            output_len: 0,
        };
        edits.len()
    ];
    let mut cursor = 0;
    for index in order {
        let edit = &edits[index];
        let range = edit.range();
        for line in &source[cursor..range.start - 1] {
            output.push(FinalLine::from_source(line));
        }

        let output_start = output.len() + 1;
        match edit {
            LineEdit::Insert { lines, .. } => {
                let ending = insertion_ending(source, range.start);
                for line in lines {
                    output.push(FinalLine {
                        content: Cow::Borrowed(line),
                        ending,
                    });
                }
                cursor = range.start - 1;
            }
            LineEdit::Replace { range, lines } => {
                let separator = replacement_separator(source, *range);
                let last_ending = source[range.end - 1].ending;
                for (line_index, line) in lines.iter().enumerate() {
                    let ending = if line_index + 1 == lines.len() {
                        last_ending
                    } else {
                        separator
                    };
                    output.push(FinalLine {
                        content: Cow::Borrowed(line),
                        ending,
                    });
                }
                cursor = range.end;
            }
            LineEdit::Delete { range } => {
                cursor = range.end;
            }
        }

        applied[index] = AppliedEdit {
            output_start,
            output_len: edit.new_line_count(),
        };
    }
    for line in &source[cursor..] {
        output.push(FinalLine::from_source(line));
    }
    (output, applied)
}

/// 插入的新行使用插入点前一行或目标行的换行符风格，最后回退到 LF
fn insertion_ending<'a>(source: &[Line<'a>], line: usize) -> &'a str {
    if line >= 2 {
        let previous = source[line - 2].ending;
        if !previous.is_empty() {
            return previous;
        }
    }
    let target = source[line - 1].ending;
    if !target.is_empty() {
        return target;
    }
    "\n"
}

/// 被替换区域内部的换行符风格；最后一行没有换行符时参考前一行
fn replacement_separator<'a>(source: &[Line<'a>], range: LineRange) -> &'a str {
    for line in source[range.start - 1..range.end].iter().rev() {
        if !line.ending.is_empty() {
            return line.ending;
        }
    }
    if range.start >= 2 {
        let previous = source[range.start - 2].ending;
        if !previous.is_empty() {
            return previous;
        }
    }
    "\n"
}

fn render_edit_output(output: &[FinalLine<'_>], applied: &[AppliedEdit]) -> String {
    if output.is_empty() {
        return "空文件".to_owned();
    }

    let mut sections = Vec::with_capacity(applied.len());
    for applied in applied {
        let start = applied.output_start.saturating_sub(1).max(1);
        let end = applied
            .output_start
            .saturating_add(applied.output_len)
            .min(output.len());
        let mut section = String::new();
        for line_number in start..=end {
            if !section.is_empty() {
                section.push('\n');
            }
            section.push_str(&format!(
                "{line_number}: {}",
                output[line_number - 1].content
            ));
        }
        sections.push(section);
    }
    sections.join("\n\n")
}

#[cfg(test)]
async fn exec_async(parameters: Value, cancel: CancellationToken) -> ToolExecResult {
    let system = System::new("sqlite::memory:").await.unwrap();
    exec_async_with_agent(system, "test-agent".to_owned(), parameters, cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn system() -> System {
        System::new("sqlite::memory:").await.unwrap()
    }

    async fn execute(parameters: Value) -> Result<RawToolResult, String> {
        exec_async(parameters, CancellationToken::new())
            .await
            .expect("the tool must not be cancelled")
    }

    async fn execute_error(parameters: Value) -> String {
        match execute(parameters).await {
            Ok(_) => panic!("expected the tool to fail"),
            Err(error) => error,
        }
    }

    fn parameters(path: &Path, edits: Value) -> Value {
        json!({
            "path": path.to_string_lossy(),
            "edits": edits
        })
    }

    async fn file_content(path: &Path) -> String {
        tokio::fs::read_to_string(path).await.unwrap()
    }

    #[tokio::test]
    async fn replaces_lines_and_shows_the_edited_region() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "first\nsecond\nthird\nfourth\n")
            .await
            .unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "replace", "range": [2, 3], "lines": ["SECOND", "THIRD"] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "1: first\n2: SECOND\n3: THIRD\n4: fourth");
        assert_eq!(file_content(&path).await, "first\nSECOND\nTHIRD\nfourth\n");
    }

    #[tokio::test]
    async fn inserts_lines_before_the_given_line() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc\n").await.unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "insert", "range": 2, "lines": ["x", "y"] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "1: a\n2: x\n3: y\n4: b");
        assert_eq!(file_content(&path).await, "a\nx\ny\nb\nc\n");
    }

    #[tokio::test]
    async fn deletes_lines_and_shows_the_remaining_neighbours() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc\nd\ne\n").await.unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "delete", "range": [2, 3] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "1: a\n2: d");
        assert_eq!(file_content(&path).await, "a\nd\ne\n");
    }

    #[tokio::test]
    async fn handles_edits_at_the_file_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc\n").await.unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "insert", "range": 1, "lines": ["start"] },
                { "type": "delete", "range": 3 }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "1: start\n2: a\n\n3: b");
        assert_eq!(file_content(&path).await, "start\na\nb\n");
    }

    #[tokio::test]
    async fn replacing_with_no_lines_deletes_the_range() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc\n").await.unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "replace", "range": 2, "lines": [] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "1: a\n2: c");
        assert_eq!(file_content(&path).await, "a\nc\n");
    }

    #[tokio::test]
    async fn applies_multiple_edits_to_the_original_line_numbers() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n")
            .await
            .unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "replace", "range": 8, "lines": ["eight"] },
                { "type": "insert", "range": 2, "lines": ["two-and-half"] },
                { "type": "delete", "range": [4, 5] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(
            result.text,
            "6: 7\n7: eight\n8: 9\n\n1: 1\n2: two-and-half\n3: 2\n\n4: 3\n5: 6"
        );
        assert_eq!(
            file_content(&path).await,
            "1\ntwo-and-half\n2\n3\n6\n7\neight\n9\n10\n"
        );
    }

    #[tokio::test]
    async fn rejects_overlapping_edits_without_touching_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc\n").await.unwrap();

        let error = execute_error(parameters(
            &path,
            json!([
                { "type": "replace", "range": [1, 2], "lines": ["x"] },
                { "type": "insert", "range": 2, "lines": ["y"] }
            ]),
        ))
        .await;
        assert_eq!(error, "参数 edits 非法，edits[0] 与 edits[1] 的行号重叠");
        assert_eq!(file_content(&path).await, "a\nb\nc\n");
    }

    #[tokio::test]
    async fn rejects_out_of_range_edits_without_touching_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc\n").await.unwrap();

        let error = execute_error(parameters(
            &path,
            json!([
                { "type": "replace", "range": [2, 4], "lines": ["x"] }
            ]),
        ))
        .await;
        assert_eq!(
            error,
            "参数 edits[0].range 非法，行号超出文件范围；文件共 3 行"
        );
        assert_eq!(file_content(&path).await, "a\nb\nc\n");
    }

    #[tokio::test]
    async fn rejects_editing_an_empty_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("empty.txt");
        tokio::fs::write(&path, "").await.unwrap();

        let error = execute_error(parameters(
            &path,
            json!([
                { "type": "insert", "range": 1, "lines": ["x"] }
            ]),
        ))
        .await;
        assert_eq!(
            error,
            format!(
                "文件{}为空，无法进行行编辑；请使用 write 工具写入内容",
                path.to_string_lossy()
            )
        );
    }

    #[tokio::test]
    async fn preserves_a_bom_and_crlf_line_endings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "\u{feff}first\r\nsecond\r\nthird\r\n")
            .await
            .unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "replace", "range": 2, "lines": ["changed"] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "1: first\n2: changed\n3: third");
        assert_eq!(
            file_content(&path).await,
            "\u{feff}first\r\nchanged\r\nthird\r\n"
        );
    }

    #[tokio::test]
    async fn preserves_line_endings_outside_the_edited_region() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\r\nb\nc").await.unwrap();

        execute(parameters(
            &path,
            json!([
                { "type": "replace", "range": 2, "lines": ["B1", "B2"] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(file_content(&path).await, "a\r\nB1\nB2\nc");
    }

    #[tokio::test]
    async fn preserves_a_missing_trailing_newline() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\nc").await.unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "replace", "range": 3, "lines": ["C", "D"] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "2: b\n3: C\n4: D");
        assert_eq!(file_content(&path).await, "a\nb\nC\nD");
    }

    #[tokio::test]
    async fn deleting_every_line_reports_an_empty_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "a\nb\n").await.unwrap();

        let result = execute(parameters(
            &path,
            json!([
                { "type": "delete", "range": [1, 2] }
            ]),
        ))
        .await
        .unwrap();

        assert_eq!(result.text, "空文件");
        assert_eq!(file_content(&path).await, "");
    }

    #[tokio::test]
    async fn rejects_invalid_parameters() {
        assert_eq!(
            execute_error(json!(null)).await,
            "参数非法，工具参数必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({ "path": "", "edits": [] })).await,
            "参数 path 非法，path 必须是非空字符串"
        );
        assert_eq!(
            execute_error(json!({ "path": "a", "edits": [] })).await,
            "参数 edits 非法，edits 必须是至少包含一个行编辑的数组"
        );
        assert_eq!(
            execute_error(json!({ "path": "a", "edits": [1] })).await,
            "参数 edits[0] 非法，每个行编辑必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{
                    "type": "replace",
                    "range": 1,
                    "lines": [],
                    "unknown": true
                }]
            }))
            .await,
            "参数 edits[0].unknown 非法，不支持该参数"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "move", "range": 1 }]
            }))
            .await,
            "参数 edits[0].type 非法，type 必须是 replace、insert 或 delete"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "replace", "lines": [] }]
            }))
            .await,
            "参数 edits[0].range 非法，range 是必填参数"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "insert", "range": [1, 2], "lines": ["x"] }]
            }))
            .await,
            "参数 edits[0].range 非法，insert 编辑的 range 必须是单个行号"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "replace", "range": [1, 2, 3], "lines": [] }]
            }))
            .await,
            "参数 edits[0].range 非法，range 数组必须恰好包含开始行号和结束行号"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "replace", "range": [2, 1], "lines": [] }]
            }))
            .await,
            "参数 edits[0].range 非法，开始行号不能大于结束行号"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "replace", "range": 0, "lines": [] }]
            }))
            .await,
            "参数 edits[0].range 非法，行号必须是自然数"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "insert", "range": 1 }]
            }))
            .await,
            "参数 edits[0].lines 非法，lines 必须是字符串数组"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "insert", "range": 1, "lines": [] }]
            }))
            .await,
            "参数 edits[0].lines 非法，insert 编辑的 lines 不能为空"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "replace", "range": 1, "lines": [1] }]
            }))
            .await,
            "参数 edits[0].lines[0] 非法，行内容必须是字符串"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "replace", "range": 1, "lines": ["a\nb"] }]
            }))
            .await,
            "参数 edits[0].lines[0] 非法，行内容不能包含换行符"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "delete", "range": 1, "lines": [] }]
            }))
            .await,
            "参数 edits[0].lines 非法，delete 编辑不支持 lines"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "edits": [{ "type": "delete", "range": 1 }],
                "unknown": true
            }))
            .await,
            "参数 unknown 非法，不支持该参数"
        );
    }

    #[tokio::test]
    async fn rejects_missing_files_and_directories() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.txt");
        assert_eq!(
            execute_error(parameters(
                &missing,
                json!([{ "type": "delete", "range": 1 }])
            ))
            .await,
            format!("文件{}不存在", missing.to_string_lossy())
        );

        let category = directory.path().join("category");
        tokio::fs::create_dir(&category).await.unwrap();
        assert_eq!(
            execute_error(parameters(
                &category,
                json!([{ "type": "delete", "range": 1 }])
            ))
            .await,
            format!("路径{}是目录，不是文件", category.to_string_lossy())
        );
    }

    #[tokio::test]
    async fn interaction_requests_approval_only_for_valid_parameters() {
        let valid = parameters(
            Path::new("sample.txt"),
            json!([
                { "type": "replace", "range": [4, 5], "lines": ["新行1", "新行2"] },
                { "type": "insert", "range": 11, "lines": ["插入行1", "插入行2"] },
                { "type": "delete", "range": [34, 35] }
            ]),
        );
        let Interaction::Approval { message } =
            interact(system().await, "agent".to_owned(), &valid).unwrap()
        else {
            panic!("a valid edit_line call must request approval");
        };
        assert!(message.contains("编辑文件：sample.txt"));
        assert!(message.contains("共 3 个编辑"));
        assert!(message.contains("替换第 4-5 行为：\n  新行1\n  新行2"));
        assert!(message.contains("在第 11 行之前插入：\n  插入行1\n  插入行2"));
        assert!(message.contains("删除第 34-35 行"));

        assert!(matches!(
            interact(
                system().await,
                "agent".to_owned(),
                &json!({ "path": "a", "edits": [] })
            ),
            Err(InteractionError::InvalidParameter { name, .. }) if name == "edit_line"
        ));
    }

    #[tokio::test]
    async fn preflight_short_circuits_only_a_rejected_approval() {
        let parameters = parameters(
            Path::new("sample.txt"),
            json!([{ "type": "delete", "range": 1 }]),
        );
        let rejected = preflight(
            system().await,
            "agent".to_owned(),
            &parameters,
            InteractionResult::Approval {
                is_approved: false,
                reject_reason: "不允许编辑".to_owned(),
            },
        )
        .expect("a rejected approval must not execute the tool")
        .expect("a rejected approval must produce a tool result");
        assert_eq!(rejected.text, "（工具被拒绝：edit_line）\n不允许编辑");

        assert!(
            preflight(
                system().await,
                "agent".to_owned(),
                &parameters,
                InteractionResult::Approval {
                    is_approved: true,
                    reject_reason: String::new(),
                },
            )
            .unwrap()
            .is_none()
        );
        assert!(matches!(
            preflight(
                system().await,
                "agent".to_owned(),
                &parameters,
                InteractionResult::None
            ),
            Err(PreflightError::ResultVariantMismatch { name }) if name == "edit_line"
        ));
    }

    #[tokio::test]
    async fn cancellation_wins_over_editing() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            exec_async(
                json!({
                    "path": "sample.txt",
                    "edits": [{ "type": "delete", "range": 1 }]
                }),
                cancel
            )
            .await
            .is_none()
        );
    }
}
