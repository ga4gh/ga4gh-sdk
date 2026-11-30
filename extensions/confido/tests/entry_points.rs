//! CLI and installed-Python entry points use the shared Rust admission path.
#![cfg(unix)]
#[path = "support/session_binding.rs"]
mod support;
use std::{
    process::{Command, Output},
    time::Duration,
};
use support::{Mode, Peer};

async fn run(peer: &Peer, python: Option<String>) -> Output {
    let home = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(
        peer.config
            .extension_registry
            .as_ref()
            .unwrap()
            .parent()
            .unwrap(),
        home.path().join(".ga4gh-cli"),
    )
    .unwrap();
    std::fs::write(
        home.path().join(".ga4gh-cli/config.json"),
        serde_json::json!({"TES":{
            "base_path": peer.config.base_path.as_str(), "bearer_access_token":"SECRET-SERVICE-TOKEN",
            "extensions": peer.config.extra["extensions"], "timeouts":{"discovery":30,"request":30}
        }})
        .to_string(),
    )
    .unwrap();
    tokio::task::spawn_blocking(move || {
        let mut command = if let Some(python) = python {
            let mut command = Command::new(python);
            // Keep the sensitive test marker out of the source: Python tracebacks
            // may quote the failing source line as well as the exception message.
            command.args(["-c", "import os\nfrom ga4gh_sdk import Configuration, Transport\nc = Configuration('https://unused.invalid')\nc.from_file('TES')\nprint(Transport(c).post('tasks', {'payload': os.environ['GA4GH_FIXTURE_BODY']}))"]);
            command.env("GA4GH_FIXTURE_BODY", "SECRET-PROTECTED-BODY");
            command
        } else {
            let mut command = Command::new(std::env::var_os("GA4GH_CLI").expect("set GA4GH_CLI to the built SDK CLI"));
            command.args(["service-info", "--service", "TES"]);
            command
        };
        command.env("HOME", home.path()).env_remove("GA4GH_CLI_PROFILE").env_remove("RUST_LOG");
        let output = command.output().unwrap();
        for stream in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains("SECRET"));
        }
        output
    }).await.unwrap()
}

async fn entry_point_contract(python: Option<String>) {
    let peer = Peer::start(Mode::Good).await;
    let result = run(&peer, python.clone()).await;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(peer.protected_count(), 1);
    for (mode, category) in [
        (Mode::InvalidSignature, "status Some(14)"),
        (Mode::Rejected, "status Some(15)"),
        (Mode::Replay, "status Some(13)"),
    ] {
        let peer = Peer::start(mode).await;
        if matches!(mode, Mode::Replay) {
            assert!(run(&peer, python.clone()).await.status.success());
        }
        let result = run(&peer, python.clone()).await;
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(category));
        tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
            .await
            .unwrap();
        assert_eq!(
            peer.protected_count(),
            usize::from(matches!(mode, Mode::Replay))
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_required_binding_contract() {
    entry_point_contract(None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs installed Python bindings: GA4GH_SESSION_BINDING_PYTHON=/absolute/path/to/python"]
async fn installed_python_required_binding_contract() {
    entry_point_contract(Some(
        std::env::var("GA4GH_SESSION_BINDING_PYTHON")
            .expect("select the interpreter with installed bindings"),
    ))
    .await;
}
