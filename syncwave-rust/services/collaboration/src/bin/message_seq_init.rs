#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_collaboration::message_seq_init::run().await {
        Ok(report) => {
            match serde_json::to_string_pretty(&report) {
                Ok(json) => println!("{json}"),
                Err(_) => {
                    eprintln!("collaboration-message-seq-init: report_encoding_failed");
                    return std::process::ExitCode::FAILURE;
                }
            }
            if report.is_ok() {
                std::process::ExitCode::SUCCESS
            } else {
                std::process::ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("collaboration-message-seq-init: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
