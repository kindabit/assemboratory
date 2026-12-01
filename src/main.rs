use assemboratory::{System, http::run_http_entrance};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _logging_worker_guard = assemboratory::init_logging()?;

    let database_url = std::env::var("ASSEMBORATORY_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://assemboratory.sqlite?mode=rwc".to_owned());
    let system = System::new(&database_url).await?;

    let address =
        std::env::var("ASSEMBORATORY_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:4000".to_owned());
    run_http_entrance(system, &address).await?;

    Ok(())
}
