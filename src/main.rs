use assemboratory::{System, http::run_http_entrance};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _logging_worker_guard = assemboratory::init_logging()?;

    let database_url = std::env::var("ASSEMBORATORY_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://assemboratory.sqlite?mode=rwc".to_owned());
    let system = System::new(&database_url).await?;

    let address =
        std::env::var("ASSEMBORATORY_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:4000".to_owned());

    let http_shutdown = CancellationToken::new();
    let shutdown_task = tokio::spawn({
        let system = system.clone();
        let http_shutdown = http_shutdown.clone();
        async move {
            let system_requested_shutdown = tokio::select! {
                result = tokio::signal::ctrl_c() => {
                    if let Err(error) = result {
                        tracing::error!(%error, "failed to listen for Ctrl+C");
                    }
                    false
                }
                _ = system.wait_for_shutdown_request() => {
                    tracing::info!("system requested shutdown");
                    true
                }
            };
            http_shutdown.cancel();
            system_requested_shutdown
        }
    });

    // 先关闭外围入口，再清理核心设施；即使 HTTP 入口出错也要执行 System 清理。
    let http_result = run_http_entrance(system.clone(), &address, http_shutdown.clone()).await;
    let system_requested_shutdown = if http_shutdown.is_cancelled() {
        // token 取消和任务结束之间可能存在短暂间隔，等待任务返回关闭原因。
        shutdown_task.await?
    } else {
        // HTTP 入口自行结束时，不再保留等待信号的 System 引用。
        shutdown_task.abort();
        let _ = shutdown_task.await;
        false
    };
    system.shutdown().await;
    http_result?;

    if system_requested_shutdown {
        return Err("system requested shutdown after an internal error".into());
    }
    Ok(())
}
