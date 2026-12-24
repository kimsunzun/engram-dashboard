//! A test child as the root of a process tree (`platform::spawn`): launch it, then cut the child and every descendant.
//! Used by `tests/runtime_real_hosts.rs` and `tests/acp_record.rs`, and by the daemon crate's `tests/acp_chat_live.rs` (`#[path]`).

use std::process::{Child, Command};
use std::time::Duration;

use engram_dashboard_base::testing::wait_until;
use engram_dashboard_platform::spawn::{prepare_tree_root, TreeRoot};

/// Spawns `command` as the root of a process tree and wakes it — a failure cuts what started and panics.
pub fn spawn_tree(command: &mut Command, what: &str) -> (Child, TreeRoot) {
    prepare_tree_root(command);
    let mut child = command
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {what}: {e}"));
    let tree = match TreeRoot::attach(&child) {
        Ok(tree) => tree,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("tie {what} to a process tree: {e}");
        }
    };
    if let Err(e) = tree.start(&child) {
        end_tree(&tree, &mut child, what);
        panic!("wake {what}: {e}");
    }
    (child, tree)
}

/// Cuts `tree` and waits until the child and every member have exited, so removing the test's folder does not race a
/// descendant. A tree still alive after 10 s panics (only prints while already panicking).
pub fn end_tree(tree: &TreeRoot, child: &mut Child, what: &str) {
    let _ = tree.kill(child);
    let _ = child.wait();
    if !wait_until(Duration::from_secs(10), || tree.members_gone()) {
        let message = format!("{what}: its process tree outlived the kill for 10 s");
        if std::thread::panicking() {
            eprintln!("{message}");
        } else {
            panic!("{message}");
        }
    }
}
