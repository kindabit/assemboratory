//! 退出流程伪代码：
//! ```text
//! 同时等待 Ctrl + C 、 wait_for_immediate_shutdown_signal 和 EOF
//! if 收到 Ctrl + C {
//!     取消 http token
//!     等待 run_http_entrance 返回
//!     执行 System.shutdown 然后退出，此时关闭原因为 CtrlC
//! }
//! if 收到 wait_for_immediate_shutdown_signal {
//!     取消 http token
//!     等待 run_http_entrance 返回
//!     执行 System.shutdown 然后退出，此时关闭原因为 InternalError
//! }
//! if 收到 EOF {
//!     取消 http token
//!     等待 run_http_entrance 返回
//!     启动轮询流程
//!     同时等待 Ctrl + C 、 wait_for_immediate_shutdown_signal 和 wait_for_safe_shutdown_signal
//!     if 收到 Ctrl + C {
//!         执行 System.shutdown 然后退出，此时关闭原因为 CtrlC
//!     }
//!     if 收到 wait_for_immediate_shutdown_signal {
//!         执行 System.shutdown 然后退出，此时关闭原因为 InternalError
//!     }
//!     if 收到 wait_for_safe_shutdown_signal {
//!         执行 System.shutdown 然后退出，此时关闭原因为 Eof
//!     }
//! }
//! ```

use std::io::Read;

use assemboratory::{System, http::run_http_entrance};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShutdownReason {
    CtrlC,
    InternalError,
    Eof,
}

async fn wait_for_ctrl_c() -> ShutdownReason {
    match tokio::signal::ctrl_c().await {
        Ok(()) => ShutdownReason::CtrlC,
        Err(error) => {
            tracing::error!(%error, "failed to listen for Ctrl+C");
            ShutdownReason::InternalError
        }
    }
}

fn listen_for_stdin_eof() -> tokio::sync::oneshot::Receiver<std::io::Result<()>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    // 独立线程可以在 main 返回后随进程结束；spawn_blocking 则可能让运行时等待 stdin。
    drop(std::thread::spawn(move || {
        let result = (|| {
            let stdin = std::io::stdin();
            let mut stdin = stdin.lock();
            let mut buffer = [0; 8192];
            loop {
                match stdin.read(&mut buffer) {
                    Ok(0) => return Ok(()),
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
        })();
        let _ = sender.send(result);
    }));
    receiver
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _logging_worker_guard = assemboratory::init_logging()?;

    let database_url = std::env::var("ASSEMBORATORY_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://assemboratory.sqlite?mode=rwc".to_owned());
    let system = System::new(&database_url).await?;

    let address =
        std::env::var("ASSEMBORATORY_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:4000".to_owned());

    let http_shutdown = CancellationToken::new();
    let mut stdin_eof = listen_for_stdin_eof();
    let shutdown_task = tokio::spawn({
        let system = system.clone();
        let http_shutdown = http_shutdown.clone();
        async move {
            let reason = tokio::select! {
                biased;
                _ = system.wait_for_immediate_shutdown_signal() => {
                    tracing::info!("system requested immediate shutdown");
                    ShutdownReason::InternalError
                }
                reason = wait_for_ctrl_c() => reason,
                result = &mut stdin_eof => {
                    match result {
                        Ok(Ok(())) => ShutdownReason::Eof,
                        Ok(Err(error)) => {
                            tracing::error!(%error, "failed to read standard input");
                            ShutdownReason::InternalError
                        }
                        Err(error) => {
                            tracing::error!(%error, "standard input listener terminated unexpectedly");
                            ShutdownReason::InternalError
                        }
                    }
                }
            };
            http_shutdown.cancel();
            reason
        }
    });

    // 先关闭外围入口，再清理核心设施；即使 HTTP 入口出错也要执行 System 清理。
    let http_result = run_http_entrance(system.clone(), &address, http_shutdown.clone()).await;
    // HTTP 非 cancel 退出只是移除外围入口，System 继续运行，直到关闭任务收到信号。
    let initial_reason = shutdown_task.await?;

    let shutdown_reason = if initial_reason == ShutdownReason::Eof {
        let polling_task = tokio::spawn({
            let system = system.clone();
            async move { system.run_safe_shutdown_polling().await }
        });
        let reason = tokio::select! {
            biased;
            _ = system.wait_for_immediate_shutdown_signal() => ShutdownReason::InternalError,
            reason = wait_for_ctrl_c() => reason,
            _ = system.wait_for_safe_shutdown_signal() => ShutdownReason::Eof,
        };
        // 无论因何种原因结束等待，都不能让数据库轮询与 System 清理并发执行。
        polling_task.abort();
        let _ = polling_task.await;
        reason
    } else {
        initial_reason
    };

    system.shutdown().await;
    http_result?;

    if shutdown_reason == ShutdownReason::InternalError {
        return Err("system requested shutdown after an internal error".into());
    }
    Ok(())
}
