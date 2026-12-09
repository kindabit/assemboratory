use std::{path::PathBuf, process::Stdio, sync::Arc};

use serde_json::{Value, json};
use tokio::{io::AsyncReadExt, process::Command};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        Interaction, InteractionError, InteractionResult, PreflightError, RawToolResult,
        ToolDefinition, ToolExecOutcome, ToolExecResult, agent_cwd, rejected_by_approval,
        text_error,
    },
};

const MAX_DISPLAYED_OUTPUT_LINES: usize = 100;

#[derive(Clone, Copy)]
enum ShellKind {
    Cmd,
    PowerShell,
    #[cfg_attr(windows, allow(dead_code))]
    Posix,
}

#[derive(Clone)]
pub(in crate::service::tool_store) struct ShellSpec {
    pub name: String,
    program: String,
    kind: ShellKind,
}

pub(in crate::service::tool_store) fn detect_shells() -> Vec<ShellSpec> {
    #[cfg(windows)]
    const CANDIDATES: &[(&str, &str, ShellKind)] = &[
        ("cmd", "cmd.exe", ShellKind::Cmd),
        ("powershell", "powershell.exe", ShellKind::PowerShell),
        ("pwsh", "pwsh.exe", ShellKind::PowerShell),
    ];
    #[cfg(not(windows))]
    const CANDIDATES: &[(&str, &str, ShellKind)] = &[
        ("sh", "sh", ShellKind::Posix),
        ("bash", "bash", ShellKind::Posix),
        ("pwsh", "pwsh", ShellKind::PowerShell),
        ("powershell", "powershell", ShellKind::PowerShell),
    ];

    CANDIDATES
        .iter()
        .filter(|(_, program, _)| executable_exists(program))
        .map(|(name, program, kind)| ShellSpec {
            name: (*name).to_owned(),
            program: (*program).to_owned(),
            kind: *kind,
        })
        .collect()
}

fn executable_exists(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .map(|directory| directory.join(program))
                .any(|path| is_executable(&path))
        })
        .unwrap_or(false)
}

#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &std::path::Path) -> bool {
    path.is_file()
}

pub(in crate::service::tool_store) fn shell(shells: &[ShellSpec]) -> ToolDefinition {
    let available = if shells.is_empty() {
        "未检测到可用 Shell".to_owned()
    } else {
        shells
            .iter()
            .map(|shell| shell.name.as_str())
            .collect::<Vec<_>>()
            .join("、")
    };
    let shell_names: Vec<_> = shells.iter().map(|shell| shell.name.clone()).collect();
    ToolDefinition {
        name: "shell".to_owned(),
        description: crate::service::prompt::render_template(
            "tool_store/built_in/shell.md",
            include_str!("./shell.md"),
            minijinja::context! { shell_type => available },
        ),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "shell": {
                    "type": "string",
                    "enum": shell_names,
                    "description": "Shell 类型"
                },
                "command": {
                    "type": "string",
                    "description": "要在 Shell 中执行的命令"
                },
                "is_async": {
                    "type": "boolean",
                    "description": "是否异步执行；异步结果会在完成后作为新的用户消息返回"
                },
                "title": {
                    "type": "string",
                    "minLength": 1,
                    "description": "异步调用标题；is_async 为 true 时必填"
                }
            },
            "required": ["shell", "command", "is_async"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact,
        approval_path: None,
        preflight,
    }
}

fn exec(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecOutcome {
    match prepare(system.clone(), &parameters) {
        Ok((spec, command, true)) => ToolExecOutcome::Async {
            title: String::new(),
            receipt: RawToolResult {
                text: String::new(),
                media_list: Vec::new(),
            },
            task: Box::pin(run_agent_shell(system, agent_id, spec, command, cancel)),
        },
        Ok((spec, command, false)) => ToolExecOutcome::Sync(Box::pin(run_agent_shell(
            system, agent_id, spec, command, cancel,
        ))),
        Err(error) => ToolExecOutcome::Sync(Box::pin(async move { text_error(error) })),
    }
}

/// shell 调用需要真实用户审批；参数非法时不发起审批，直接报错
fn interact(
    system: System,
    _agent_id: String,
    parameters: &Value,
) -> Result<Interaction, InteractionError> {
    let (spec, command, is_async) =
        prepare(system, parameters).map_err(|error| InteractionError::InvalidParameter {
            name: "shell".to_owned(),
            error,
        })?;
    Ok(Interaction::Approval {
        message: approval_message(&spec.name, &command, is_async),
    })
}

fn approval_message(shell: &str, command: &str, is_async: bool) -> String {
    let mut message = format!("Shell：{shell}\n命令：\n{command}");
    if is_async {
        message.push_str("\n\n该命令以异步方式执行，执行结果会在完成后作为新的用户消息返回");
    }
    message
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
            name: "shell".to_owned(),
        });
    };
    Ok(rejected_by_approval(
        "shell",
        parameters,
        is_approved,
        reject_reason,
    ))
}

fn prepare(system: System, parameters: &Value) -> Result<(ShellSpec, String, bool), String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "shell" | "command" | "is_async" | "title"))
    {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }
    let shell_name = match parameters.get("shell") {
        Some(Value::String(shell)) if !shell.is_empty() => shell,
        _ => return Err("参数 shell 非法，shell 必须是非空字符串".to_owned()),
    };
    let command = match parameters.get("command") {
        Some(Value::String(command)) => command.clone(),
        _ => return Err("参数 command 非法，command 必须是字符串".to_owned()),
    };
    let is_async = match parameters.get("is_async") {
        Some(Value::Bool(is_async)) => *is_async,
        _ => {
            return Err("参数 is_async 非法，is_async 必须是布尔值".to_owned());
        }
    };
    match parameters.get("title") {
        Some(Value::String(title)) if !title.trim().is_empty() && !title.contains(['\r', '\n']) => {
        }
        None if !is_async => {}
        Some(_) => {
            return Err(
                "参数 title 非法，title 必须是不含换行的非空字符串；异步调用必须提供 title"
                    .to_owned(),
            );
        }
        None => return Err("参数 title 非法，异步调用必须提供 title".to_owned()),
    }
    let Some(spec) = system.tool_store().shell_spec(shell_name) else {
        return Err(format!(
            "参数 shell 非法，未检测到名为 {shell_name} 的可用 Shell"
        ));
    };
    Ok((spec, command, is_async))
}

async fn run_agent_shell(
    system: System,
    agent_id: String,
    spec: ShellSpec,
    command: String,
    cancel: CancellationToken,
) -> ToolExecResult {
    let cwd = match agent_cwd(&system, &agent_id).await {
        Ok(cwd) => cwd,
        Err(error) => return text_error(error),
    };
    run_shell_inner(spec, command, Some(cwd), cancel).await
}

#[cfg(test)]
async fn run_shell(spec: ShellSpec, command: String, cancel: CancellationToken) -> ToolExecResult {
    run_shell_inner(spec, command, None, cancel).await
}

async fn run_shell_inner(
    spec: ShellSpec,
    command: String,
    cwd: Option<PathBuf>,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }

    let mut process = Command::new(&spec.program);
    if let Some(cwd) = cwd {
        process.current_dir(cwd);
    }
    process
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Future 被 shutdown 直接 drop 时，至少保证 Shell 自身一定收到终止请求。
        .kill_on_drop(true);
    match spec.kind {
        ShellKind::Cmd => configure_cmd(&mut process, &command),
        ShellKind::PowerShell => {
            process
                .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                .arg(command);
        }
        ShellKind::Posix => {
            process.arg("-c").arg(command);
        }
    }
    #[cfg(unix)]
    process.process_group(0);

    let mut child = match process.spawn() {
        Ok(child) => child,
        Err(error) => return shell_error(format!("无法启动 {}：{error}", spec.name)),
    };
    let mut process_tree = match platform::ProcessTree::attach(&mut child) {
        Ok(process_tree) => process_tree,
        Err(error) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return shell_error(format!("无法建立进程树管理：{error}"));
        }
    };

    let mut stdout = child.stdout.take().expect("Shell stdout must be piped");
    let mut stderr = child.stderr.take().expect("Shell stderr must be piped");
    let stdout_task = tokio::spawn(async move {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).await.map(|_| output)
    });
    let stderr_task = tokio::spawn(async move {
        let mut output = Vec::new();
        stderr.read_to_end(&mut output).await.map(|_| output)
    });

    let wait_result = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            if let Err(error) = process_tree.kill() {
                tracing::warn!(%error, "failed to kill Shell process tree; falling back to Shell process");
            }
            let _ = child.start_kill();
            let _ = child.wait().await;
            stdout_task.abort();
            stderr_task.abort();
            return None;
        }
        result = child.wait() => result,
    };
    if let Err(error) = wait_result {
        stdout_task.abort();
        stderr_task.abort();
        return shell_error(format!("等待 Shell 退出失败：{error}"));
    }

    let stdout = match stdout_task.await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return shell_error(format!("读取 Shell 标准输出失败：{error}")),
        Err(error) => return shell_error(format!("读取 Shell 标准输出任务失败：{error}")),
    };
    let stderr = match stderr_task.await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return shell_error(format!("读取 Shell 错误输出失败：{error}")),
        Err(error) => return shell_error(format!("读取 Shell 错误输出任务失败：{error}")),
    };
    if let Err(error) = process_tree.disarm() {
        return shell_error(format!("解除进程树退出清理失败：{error}"));
    }

    match build_shell_result(&stdout, &stderr).await {
        Ok(result) => Some(Ok(result)),
        Err(error) => shell_error(error),
    }
}

/// cmd.exe 自行解析 `/c` 之后的命令行，不遵循 Windows 的 argv 引用规则。
/// `/s` 会剥掉命令最外层的一对引号，因此用 raw_arg 传入被一对引号包裹的原始命令，
/// 避免 Rust 把命令中的 `"` 转义成 `\"`（cmd 不识别反斜杠转义）。
#[cfg(windows)]
fn configure_cmd(process: &mut Command, command: &str) {
    process
        .args(["/d", "/s", "/c"])
        .raw_arg(format!("\"{command}\""));
}

/// Cmd 只会在 Windows 上被检测到；此实现仅用于让 match 覆盖所有平台。
#[cfg(not(windows))]
fn configure_cmd(process: &mut Command, command: &str) {
    process.args(["/d", "/s", "/c"]).arg(command);
}

fn shell_error(error: String) -> ToolExecResult {
    text_error(error)
}

async fn build_shell_result(stdout: &[u8], stderr: &[u8]) -> Result<RawToolResult, String> {
    if stdout.is_empty() && stderr.is_empty() {
        return Ok(RawToolResult {
            text: "shell 命令没有产生任何输出".to_owned(),
            media_list: Vec::new(),
        });
    }

    let mut sections = Vec::new();
    if !stdout.is_empty() {
        let (tail, truncated) = output_tail(&decode_output(stdout));
        sections.push(output_section("标准输出", &tail));
        if truncated {
            let path = write_full_output("stdout", "标准输出", stdout).await?;
            sections.push(format!("完整标准输出文件：{path}"));
        }
    }
    if !stderr.is_empty() {
        let (tail, truncated) = output_tail(&decode_output(stderr));
        sections.push(output_section("错误输出", &tail));
        if truncated {
            let path = write_full_output("stderr", "错误输出", stderr).await?;
            sections.push(format!("完整错误输出文件：{path}"));
        }
    }

    Ok(RawToolResult {
        text: sections.join("\n\n"),
        media_list: Vec::new(),
    })
}

fn decode_output(output: &[u8]) -> String {
    // pwsh 和显式切换到 UTF-8 的命令直接输出 UTF-8，不能被系统代码页二次解码。
    if let Ok(output) = std::str::from_utf8(output) {
        return output.to_owned();
    }

    #[cfg(windows)]
    if let Some(output) = decode_windows_output(output) {
        return output;
    }

    String::from_utf8_lossy(output).into_owned()
}

/// Windows Shell 通常使用控制台输出代码页，而不是 UTF-8。
/// 无控制台进程退回 OEM/ANSI 代码页；额外候选也兼容未继承控制台代码页的原生命令。
#[cfg(windows)]
fn decode_windows_output(output: &[u8]) -> Option<String> {
    use windows_sys::Win32::{
        Globalization::{GetACP, GetOEMCP},
        System::Console::GetConsoleOutputCP,
    };

    let console = unsafe { GetConsoleOutputCP() };
    let oem = unsafe { GetOEMCP() };
    let ansi = unsafe { GetACP() };
    [console, oem, ansi]
        .into_iter()
        .filter(|code_page| *code_page != 0)
        .find_map(|code_page| decode_windows_code_page(output, code_page))
}

#[cfg(windows)]
fn decode_windows_code_page(output: &[u8], code_page: u32) -> Option<String> {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;

    let input_len = i32::try_from(output.len()).ok()?;
    if input_len == 0 {
        return Some(String::new());
    }

    let wide_len = unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            output.as_ptr(),
            input_len,
            std::ptr::null_mut(),
            0,
        )
    };
    if wide_len <= 0 {
        return None;
    }

    let mut wide = vec![0u16; wide_len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            output.as_ptr(),
            input_len,
            wide.as_mut_ptr(),
            wide_len,
        )
    };
    if written <= 0 {
        return None;
    }
    wide.truncate(written as usize);
    Some(String::from_utf16_lossy(&wide))
}

fn output_tail(output: &str) -> (String, bool) {
    let lines: Vec<_> = output.lines().collect();
    let truncated = lines.len() > MAX_DISPLAYED_OUTPUT_LINES;
    let tail = lines[lines.len().saturating_sub(MAX_DISPLAYED_OUTPUT_LINES)..].join("\n");
    (tail, truncated)
}

fn output_section(heading: &str, output: &str) -> String {
    let mut section = format!("{heading}：");
    for line in output.lines() {
        section.push_str("\n    ");
        section.push_str(line);
    }
    section
}

async fn write_full_output(
    file_stem: &str,
    label: &str,
    contents: &[u8],
) -> Result<String, String> {
    let directory = std::env::temp_dir().join("assemboratory").join("shell");
    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(|error| format!("创建 Shell 完整输出目录失败：{error}"))?;
    let path = directory.join(format!("{}-{file_stem}.log", uuid::Uuid::new_v4()));
    tokio::fs::write(&path, contents)
        .await
        .map_err(|error| format!("写入 Shell 完整{label}文件失败：{error}"))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(windows)]
mod platform {
    use std::io;

    use tokio::process::Child;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
    };

    pub struct ProcessTree {
        job: HANDLE,
        armed: bool,
    }

    // Windows Job Object 句柄可以在不同线程间使用；其生命周期仅由本结构管理。
    unsafe impl Send for ProcessTree {}

    impl ProcessTree {
        pub fn attach(child: &mut Child) -> io::Result<Self> {
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let mut tree = Self { job, armed: true };
                tree.set_kill_on_close(true)?;
                let process = child.raw_handle().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "Shell process has already exited")
                })?;
                if AssignProcessToJobObject(job, process) == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(tree)
            }
        }

        fn set_kill_on_close(&mut self, enabled: bool) -> io::Result<()> {
            let mut information = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            information.BasicLimitInformation.LimitFlags = if enabled {
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            } else {
                0
            };
            let result = unsafe {
                SetInformationJobObject(
                    self.job,
                    JobObjectExtendedLimitInformation,
                    &information as *const _ as *const _,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if result == 0 {
                Err(io::Error::last_os_error())
            } else {
                self.armed = enabled;
                Ok(())
            }
        }

        pub fn kill(&mut self) -> io::Result<()> {
            if unsafe { TerminateJobObject(self.job, 1) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        pub fn disarm(&mut self) -> io::Result<()> {
            self.set_kill_on_close(false)
        }
    }

    impl Drop for ProcessTree {
        fn drop(&mut self) {
            unsafe {
                // armed=true 时 JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE 会终止整个 Job。
                CloseHandle(self.job);
            }
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::io;

    use tokio::process::Child;

    pub struct ProcessTree {
        process_group: i32,
        armed: bool,
    }

    impl ProcessTree {
        pub fn attach(child: &mut Child) -> io::Result<Self> {
            let process_group = child.id().ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Shell process has exited")
            })? as i32;
            Ok(Self {
                process_group,
                armed: true,
            })
        }

        pub fn kill(&mut self) -> io::Result<()> {
            let result = unsafe { libc::kill(-self.process_group, libc::SIGKILL) };
            if result == 0 {
                Ok(())
            } else {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ESRCH) {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }

        pub fn disarm(&mut self) -> io::Result<()> {
            self.armed = false;
            Ok(())
        }
    }

    impl Drop for ProcessTree {
        fn drop(&mut self) {
            if self.armed {
                let _ = self.kill();
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use std::io;

    use tokio::process::Child;

    pub struct ProcessTree;

    impl ProcessTree {
        pub fn attach(_child: &mut Child) -> io::Result<Self> {
            Ok(Self)
        }

        pub fn kill(&mut self) -> io::Result<()> {
            Ok(())
        }

        pub fn disarm(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn description_is_filled_from_detected_shells() {
        let shells = detect_shells();
        let definition = shell(&shells);
        assert!(!definition.description.contains("{{ shell_type }}"));
        for shell in shells {
            assert!(definition.description.contains(&shell.name));
        }
    }

    #[test]
    fn output_tail_keeps_only_the_last_one_hundred_lines() {
        let output = (1..=101)
            .map(|line| format!("line {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (tail, truncated) = output_tail(&output);
        assert!(truncated);
        assert!(tail.starts_with("line 2\n"));
        assert!(tail.ends_with("line 101"));
        assert_eq!(tail.lines().count(), 100);

        let (tail, truncated) = output_tail("first\nsecond");
        assert!(!truncated);
        assert_eq!(tail, "first\nsecond");
    }

    #[tokio::test]
    async fn empty_output_has_a_dedicated_result() {
        let result = build_shell_result(&[], &[]).await.unwrap();
        assert_eq!(result.text, "shell 命令没有产生任何输出");
    }

    #[test]
    fn valid_utf8_output_is_preserved() {
        let output = "中文输出🙂";
        assert_eq!(decode_output(output.as_bytes()), output);
    }

    #[cfg(windows)]
    #[test]
    fn windows_code_page_decoding_supports_gbk_chinese() {
        // “中文输出”的 GBK/代码页 936 字节序列。
        let output = [0xd6, 0xd0, 0xce, 0xc4, 0xca, 0xe4, 0xb3, 0xf6];
        assert_eq!(
            decode_windows_code_page(&output, 936).as_deref(),
            Some("中文输出")
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_shells_decode_chinese_output() {
        use windows_sys::Win32::{Globalization::GetOEMCP, System::Console::GetConsoleOutputCP};

        let console = unsafe { GetConsoleOutputCP() };
        let uses_gbk = console == 936 || (console == 0 && unsafe { GetOEMCP() } == 936);
        if !uses_gbk {
            return;
        }

        for spec in detect_shells() {
            let command = match spec.kind {
                ShellKind::Cmd => "echo 中文输出",
                ShellKind::PowerShell => "Write-Output '中文输出'",
                ShellKind::Posix => continue,
            };
            let result = run_shell(spec.clone(), command.to_owned(), CancellationToken::new())
                .await
                .unwrap()
                .unwrap();
            assert!(
                result.text.contains("中文输出"),
                "{}: {}",
                spec.name,
                result.text
            );
            assert!(
                !result.text.contains('\0'),
                "{}: {}",
                spec.name,
                result.text
            );
        }
    }

    #[tokio::test]
    async fn long_output_uses_tails_and_preserves_complete_files() {
        let stdout = (1..=101)
            .map(|line| format!("line {line}\n"))
            .collect::<String>();
        let stderr = (1..=105)
            .map(|line| format!("error {line}\n"))
            .collect::<String>();
        let result = build_shell_result(stdout.as_bytes(), stderr.as_bytes())
            .await
            .unwrap();

        assert!(result.text.starts_with("标准输出：\n    line 2\n"));
        assert!(result.text.contains("完整标准输出文件："));
        assert!(result.text.contains("错误输出：\n    error 6\n"));
        assert!(result.text.contains("完整错误输出文件："));
        let stdout_path = result
            .text
            .lines()
            .find_map(|line| line.strip_prefix("完整标准输出文件："))
            .unwrap();
        let stderr_path = result
            .text
            .lines()
            .find_map(|line| line.strip_prefix("完整错误输出文件："))
            .unwrap();
        assert_eq!(
            tokio::fs::read(stdout_path).await.unwrap(),
            stdout.as_bytes()
        );
        assert_eq!(
            tokio::fs::read(stderr_path).await.unwrap(),
            stderr.as_bytes()
        );
        tokio::fs::remove_file(stdout_path).await.unwrap();
        tokio::fs::remove_file(stderr_path).await.unwrap();
    }

    #[tokio::test]
    async fn synchronous_shell_captures_output() {
        for spec in detect_shells() {
            let command = match spec.kind {
                ShellKind::Cmd => "echo hello",
                ShellKind::PowerShell => "Write-Output hello",
                ShellKind::Posix => "printf hello",
            };
            let result = run_shell(spec.clone(), command.to_owned(), CancellationToken::new())
                .await
                .unwrap()
                .unwrap();
            assert!(
                result.text.starts_with("标准输出："),
                "{}: {}",
                spec.name,
                result.text
            );
            assert!(
                !result.text.contains("返回值"),
                "{}: {}",
                spec.name,
                result.text
            );
            assert!(
                result.text.contains("hello"),
                "{}: {}",
                spec.name,
                result.text
            );
        }
    }

    #[tokio::test]
    async fn shell_starts_in_the_supplied_agent_working_directory() {
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("cwd-marker.txt");
        for spec in detect_shells() {
            let command = match spec.kind {
                ShellKind::Cmd => "echo ok > cwd-marker.txt",
                ShellKind::PowerShell => {
                    "Set-Content -Path 'cwd-marker.txt' -Value 'ok' -NoNewline"
                }
                ShellKind::Posix => "printf ok > cwd-marker.txt",
            };
            run_shell_inner(
                spec.clone(),
                command.to_owned(),
                Some(directory.path().to_path_buf()),
                CancellationToken::new(),
            )
            .await
            .unwrap()
            .unwrap();
            let content = tokio::fs::read_to_string(&marker).await.unwrap();
            assert_eq!(content.trim().trim_start_matches('\u{feff}'), "ok");
            tokio::fs::remove_file(&marker).await.unwrap();
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn cmd_preserves_double_quotes_in_commands() {
        let Some(spec) = detect_shells()
            .into_iter()
            .find(|shell| matches!(shell.kind, ShellKind::Cmd))
        else {
            return;
        };
        let result = run_shell(
            spec,
            r#"echo abc "def" ghi"#.to_owned(),
            CancellationToken::new(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(result.text.contains(r#"abc "def" ghi"#), "{}", result.text);
        assert!(!result.text.contains(r#"\""#), "{}", result.text);
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn cancellation_kills_descendant_processes() {
        #[cfg(windows)]
        let Some(spec) = detect_shells()
            .into_iter()
            .find(|shell| matches!(shell.kind, ShellKind::PowerShell))
        else {
            return;
        };
        #[cfg(unix)]
        let Some(spec) = detect_shells()
            .into_iter()
            .find(|shell| matches!(shell.kind, ShellKind::Posix))
        else {
            return;
        };
        let directory = tempfile::tempdir().unwrap();
        let started = directory.path().join("started.txt");
        let survived = directory.path().join("survived.txt");
        #[cfg(windows)]
        let command = format!(
            "Start-Process -FilePath 'cmd.exe' -ArgumentList '/c', 'echo started > started.txt & ping -n 4 127.0.0.1 >nul & echo survived > survived.txt' -WorkingDirectory '{}' -WindowStyle Hidden\nStart-Sleep -Seconds 30",
            directory.path().display().to_string().replace('\'', "''")
        );
        #[cfg(unix)]
        let command = format!(
            "cd '{}'; (sh -c 'echo started > started.txt; sleep 3; echo survived > survived.txt') & sleep 30",
            directory.path().display()
        );

        let cancel = CancellationToken::new();
        let task = tokio::spawn(run_shell(spec, command, cancel.clone()));
        let start_result = tokio::time::timeout(Duration::from_secs(2), async {
            while !started.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        if start_result.is_err() {
            if task.is_finished() {
                let result = task.await.unwrap();
                panic!(
                    "descendant process did not start; Shell result: {}",
                    result
                        .map(|result| match result {
                            Ok(result) => result.text,
                            Err(error) => error,
                        })
                        .unwrap_or_default()
                );
            }
            panic!("descendant process did not start");
        }
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("Shell tree cancellation timed out")
            .unwrap();
        assert!(result.is_none());
        tokio::time::sleep(Duration::from_millis(3500)).await;
        assert!(
            !survived.exists(),
            "a descendant process survived Shell cancellation"
        );
    }

    #[tokio::test]
    async fn prepare_requires_a_single_line_title_only_for_async_shells() {
        let Some(spec) = detect_shells().into_iter().next() else {
            return;
        };
        let system = System::new("sqlite::memory:").await.unwrap();
        let base = json!({
            "shell": spec.name.clone(),
            "command": "echo test",
            "is_async": false
        });
        assert!(prepare(system.clone(), &base).is_ok());
        let mut asynchronous = json!({
            "shell": spec.name.clone(),
            "command": "echo test",
            "is_async": true
        });
        assert!(prepare(system.clone(), &asynchronous).is_err());
        asynchronous["title"] = Value::String("bad\ntitle".to_owned());
        assert!(prepare(system.clone(), &asynchronous).is_err());
        asynchronous["title"] = Value::String("test title".to_owned());
        assert!(prepare(system, &asynchronous).is_ok());
    }

    #[tokio::test]
    async fn cancellation_stops_waiting_for_shell() {
        let Some(spec) = detect_shells().into_iter().find(|shell| {
            matches!(shell.kind, ShellKind::Cmd) || matches!(shell.kind, ShellKind::Posix)
        }) else {
            return;
        };
        let command = if matches!(spec.kind, ShellKind::Cmd) {
            "ping -n 31 127.0.0.1 >nul"
        } else {
            "sleep 30"
        };
        let cancel = CancellationToken::new();
        let task = tokio::spawn(run_shell(spec, command.to_owned(), cancel.clone()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("Shell cancellation timed out")
            .unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn interaction_requests_approval_only_for_valid_parameters() {
        let Some(spec) = detect_shells().into_iter().next() else {
            return;
        };
        let system = System::new("sqlite::memory:").await.unwrap();
        let valid = json!({
            "shell": spec.name.clone(),
            "command": "echo test",
            "is_async": false
        });
        let Interaction::Approval { message } =
            interact(system.clone(), "agent".to_owned(), &valid).unwrap()
        else {
            panic!("a valid Shell call must request approval");
        };
        assert!(message.contains(&spec.name));
        assert!(message.contains("echo test"));
        assert!(!message.contains("异步"));

        let asynchronous = json!({
            "shell": spec.name.clone(),
            "command": "echo test",
            "is_async": true,
            "title": "test title"
        });
        let Interaction::Approval { message } =
            interact(system.clone(), "agent".to_owned(), &asynchronous).unwrap()
        else {
            panic!("a valid asynchronous Shell call must request approval");
        };
        assert!(message.contains("异步"));

        // 参数非法时工具不会产生任何副作用，交互阶段直接报错
        for invalid in [
            json!(null),
            json!({ "command": "echo test", "is_async": false }),
            json!({ "shell": "not-a-shell", "command": "echo test", "is_async": false }),
            json!({ "shell": spec.name.clone(), "command": "echo test", "is_async": true }),
        ] {
            assert!(
                matches!(
                    interact(system.clone(), "agent".to_owned(), &invalid),
                    Err(InteractionError::InvalidParameter { name, .. }) if name == "shell"
                ),
                "{invalid}"
            );
        }
    }

    #[tokio::test]
    async fn preflight_short_circuits_only_a_rejected_approval() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let parameters = json!({
            "shell": "sh",
            "command": "echo test",
            "is_async": true,
            "title": "test title"
        });
        let rejected = preflight(
            system.clone(),
            "agent".to_owned(),
            &parameters,
            InteractionResult::Approval {
                is_approved: false,
                reject_reason: "太危险".to_owned(),
            },
        )
        .expect("a rejected approval must not execute the tool")
        .expect("a rejected approval must produce a tool result");
        assert_eq!(rejected.text, "（工具被拒绝：shell/test title）\n太危险");
        assert!(rejected.media_list.is_empty());

        assert!(
            preflight(
                system.clone(),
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
                system,
                "agent".to_owned(),
                &parameters,
                InteractionResult::None
            ),
            Err(PreflightError::ResultVariantMismatch { name }) if name == "shell"
        ));
    }
}
