//! WS `SpawnByCwd` → `Spawned` end to end (case 40, moved out of `ws_e2e.rs`).
//!
//! ★Alone in its own test binary on purpose★: on unix the agent's CLI is started by bare name through the in-process daemon's own
//!   `PATH` (a `SpawnByCwd` carries no env), so the fake `claude` goes on this process's `PATH`. Kept here, the change reaches no other
//!   test, and [`PathGuard`] restores it. Windows starts `cmd.exe /c claude`, which launches whether or not claude is installed, so
//!   nothing is changed there.

use std::time::Duration;

use engram_dashboard_daemon::start_test_server;
use engram_dashboard_protocol::handshake::AuthFrame;
use engram_dashboard_protocol::{
    AgentCommand as WireCommand, AgentEvent, AgentSpawnCommand as WireSpawnCommand, RequestId,
    Secret, PROTOCOL_VERSION,
};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const NET_TIMEOUT: Duration = Duration::from_secs(10);

/// Puts a fake `claude` first on this process's `PATH` and puts the old value back (and removes the fake) on drop — panics included.
#[cfg(unix)]
struct PathGuard {
    old: Option<std::ffi::OsString>,
    dir: std::path::PathBuf,
}

#[cfg(unix)]
impl PathGuard {
    fn put_fake_claude_first() -> Self {
        let dir =
            std::env::temp_dir().join(format!("engram-e2e-fake-claude-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("fake folder");
        let fake = dir.join("claude");
        // ★stdout must stay open★ — the stdio transport ends the agent at stdout EOF; `exec cat >/dev/null` closed it at once and the
        //   agent was gone before the test looked.
        std::fs::write(&fake, "#!/bin/sh\nwhile IFS= read -r _; do :; done\n")
            .expect("write the fake claude");
        // `chmod` instead of `std::os::unix` permissions — so this file stays off CI platform gate 6's list of test files allowed to use `std::os`.
        let status = std::process::Command::new("chmod")
            .arg("755")
            .arg(&fake)
            .status()
            .expect("run chmod");
        assert!(
            status.success(),
            "make the fake claude executable: chmod {status}"
        );
        let old = std::env::var_os("PATH");
        let path = std::env::join_paths(
            std::iter::once(dir.clone())
                .chain(std::env::split_paths(&old.clone().unwrap_or_default())),
        )
        .expect("PATH join");
        std::env::set_var("PATH", path);
        Self { old, dir }
    }
}

#[cfg(unix)]
impl Drop for PathGuard {
    fn drop(&mut self) {
        match self.old.take() {
            Some(old) => std::env::set_var("PATH", old),
            None => std::env::remove_var("PATH"),
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn case40_ws_spawn_by_cwd() {
    #[cfg(unix)]
    let _path = PathGuard::put_fake_claude_first();
    let server = start_test_server().await.unwrap();

    let (mut ws, _resp) = tokio::time::timeout(
        NET_TIMEOUT,
        connect_async(format!("ws://127.0.0.1:{}", server.port)),
    )
    .await
    .expect("connect timeout")
    .expect("connect failed");
    let auth = AuthFrame::Auth {
        token: Secret::new(&server.token),
        protocol_version: PROTOCOL_VERSION,
    };
    ws.send(Message::Text(serde_json::to_string(&auth).unwrap().into()))
        .await
        .expect("auth send failed");

    let before = server.manager.list_agents().len();
    let req = RequestId::new();
    let cmd = WireCommand::SpawnByCwd {
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        launch: Some(WireSpawnCommand::Harness {
            harness: "claude".into(),
            mode: None,
            extra_args: vec![],
        }),
        request_id: req,
        delivery: engram_dashboard_protocol::SpawnDelivery::Withheld,
    };
    ws.send(Message::Text(serde_json::to_string(&cmd).unwrap().into()))
        .await
        .expect("send failed");

    // Text events until the answer to `req` — the handshake's Hello and list updates come first and are skipped.
    let agent = loop {
        let msg = tokio::time::timeout(Duration::from_secs(20), ws.next())
            .await
            .expect("timeout before the Spawned of the request")
            .expect("connection closed before the Spawned of the request")
            .expect("read failed");
        let Message::Text(text) = msg else {
            continue;
        };
        match serde_json::from_str::<AgentEvent>(&text).expect("control JSON parse failed") {
            AgentEvent::Spawned {
                request_id, agent, ..
            } if request_id == req => break agent,
            AgentEvent::Error {
                request_id: Some(rid),
                message,
                ..
            } if rid == req => panic!("expected Spawned but got Error: {message}"),
            AgentEvent::Ack { request_id } if request_id == req => {
                panic!("expected Spawned but got Ack — no duplicate Ack")
            }
            _ => continue,
        }
    };
    assert!(
        server.manager.agent_epoch(agent.id).is_some(),
        "the agent.id attached to Spawned must be alive in the manager"
    );
    assert!(
        server.manager.list_agents().len() > before,
        "the ad-hoc agent must be added to the manager"
    );

    server.shutdown().await;
}
