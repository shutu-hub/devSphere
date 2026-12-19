use std::env;
use syncwave_platform::SafeError;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-search-rebuild: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-search-rebuild: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), SafeError> {
    if env::args().len() > 1 {
        return Err(SafeError("config_invalid_message_search_arguments"));
    }
    let pool = syncwave_collaboration::message_worker::connect_runtime_postgres().await?;
    let enqueued = syncwave_collaboration::message_search::rebuild(&pool).await?;
    pool.close().await;
    println!("search_rebuild_enqueued={enqueued}");
    Ok(())
}
