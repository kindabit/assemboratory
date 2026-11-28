#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _logging_worker_guard = assemboratory::init_logging()?;

    assemboratory::playground().await?;

    Ok(())
}
