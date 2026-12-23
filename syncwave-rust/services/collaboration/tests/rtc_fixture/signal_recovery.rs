use super::{
    identity_restart_fixture::{expect_stage, media_grants},
    isolated_media_command, required, start_call_server, CandidateFixtureOptions, CandidateNode,
    EndpointSession,
};
use sqlx::PgPool;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Stdio},
    time::Duration,
};
use syncwave_platform::id::SnowflakeId;

struct BrowserProbe(Child);

impl Drop for BrowserProbe {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) async fn verify(
    pool: &PgPool,
    call: SnowflakeId,
    actors: [&EndpointSession; 2],
    binary: &str,
) {
    let app = start_call_server(145).await;
    let token_a = required("SYNCWAVE_P0_NODE_A_TOKEN");
    let mut node = CandidateNode::start(binary, &app.base, &token_a);
    let mut other = CandidateNode::start(binary, &app.base, &required("SYNCWAVE_P0_NODE_B_TOKEN"));
    node.ready(&app.http).await;
    other.ready(&app.http).await;
    let tokens = media_grants(&app, call, actors).await;

    let port = node.port;
    let mut command = isolated_media_command(required("SYNCWAVE_RTC_R0_NODE"));
    #[cfg(windows)]
    command.env("TEMP", required("TEMP"));
    let mut browser = BrowserProbe(
        command
            .arg(required("SYNCWAVE_RTC_R0_BROWSER_PROBE"))
            .env(
                "SYNCWAVE_RTC_R0_CHROMIUM",
                required("SYNCWAVE_RTC_R0_CHROMIUM"),
            )
            .env(
                "SYNCWAVE_RTC_R0_BROWSER_URL",
                format!("ws://127.0.0.1:{port}"),
            )
            .env("SYNCWAVE_RTC_R0_RESTART_NODE", "true")
            .env(
                "SYNCWAVE_RTC_R0_WRONG_NODE",
                format!("http://127.0.0.1:{}", other.port),
            )
            .env(
                "SYNCWAVE_RTC_R0_LEGACY_SIGNAL",
                required("SYNCWAVE_RTC_R0_LEGACY_SIGNAL"),
            )
            .env("SYNCWAVE_RTC_R0_SIGNAL_PUBLISHER", &tokens[0])
            .env("SYNCWAVE_RTC_R0_SIGNAL_SUBSCRIBER", &tokens[1])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start SDK signal recovery probe"),
    );
    let stdout = browser.0.stdout.take().unwrap();
    let (markers, mut observed) = tokio::sync::mpsc::unbounded_channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.starts_with("R0_SIGNAL_") {
                println!("{line}");
                let _ = markers.send(line);
            }
        }
    });
    let admission = tokio::time::timeout(Duration::from_secs(12), observed.recv())
        .await
        .expect("protected SDK admission timed out")
        .expect("SDK signal probe exited before admission");
    assert!(admission.starts_with("R0_SIGNAL_PROTECTED_VALIDATE "));
    let resume = tokio::time::timeout(Duration::from_secs(25), observed.recv())
        .await
        .expect("SDK soft recovery timed out")
        .expect("SDK signal probe exited before soft recovery");
    assert!(resume.starts_with("R0_SIGNAL_SDK_RESUME "));
    expect_stage(
        &mut observed,
        "R0_SIGNAL_RESTART_NODE",
        Duration::from_secs(5),
    )
    .await;

    let old_pid = node.process.id();
    node.process.kill().expect("stop original media process");
    let status = node
        .process
        .wait()
        .expect("wait for original media process");
    assert!(!status.success());
    drop(node);
    let mut restarted = CandidateNode::start_configured(
        binary,
        &app.base,
        &token_a,
        CandidateFixtureOptions {
            signal_port: Some(port),
            ..Default::default()
        },
    );
    restarted.ready(&app.http).await;
    assert_ne!(restarted.process.id(), old_pid);
    println!(
        "R0_SIGNAL_PROTECTED_NODE_RESTART process_replaced=true signal_address_preserved=true"
    );
    browser
        .0
        .stdin
        .take()
        .unwrap()
        .write_all(b"R0_SIGNAL_NODE_READY\n")
        .unwrap();

    let full = tokio::time::timeout(Duration::from_secs(15), observed.recv())
        .await
        .expect("SDK full recovery timed out")
        .expect("SDK signal probe exited before full recovery");
    assert!(full.starts_with("R0_SIGNAL_SDK_FULL_RECONNECT "));
    expect_stage(
        &mut observed,
        "R0_SIGNAL_SDK_BOTH_SEATS_REJOINED",
        Duration::from_secs(2),
    )
    .await;
    let status = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(status) = browser.0.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("SDK signal probe failed to exit");
    assert!(status.success());
    reader.join().unwrap();

    let binding: (String, i64) =
        sqlx::query_as("SELECT media_node_id, room_generation FROM rtc_calls WHERE id = $1")
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(binding, ("p0-a".to_owned(), 1));
    println!("R0_SIGNAL_PROTECTED_BINDING same_node=true same_generation=true");
}
