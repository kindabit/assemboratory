use assemboratory::{System, http::run_http_entrance};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _logging_worker_guard = assemboratory::init_logging()?;

    let system = System::new("sqlite://assemboratory.sqlite?mode=rwc").await?;

    run_http_entrance(system).await?;

    Ok(())
}
