//! `processes::alive` against real processes: this test's own, and a child
//! that is started and then killed.

#![cfg(windows)]

use std::process::{Command, Stdio};

use lakta_windows::processes;

#[test]
fn a_running_process_is_alive_and_a_missing_one_is_not() {
    let me = std::process::id();

    let alive = processes::alive(&[me, u32::MAX - 3]).expect("a process snapshot");

    assert_eq!(alive, vec![me]);
}

#[test]
fn a_process_that_was_killed_is_no_longer_alive() {
    let mut child = Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .expect("start a child process");
    let pid = child.id();
    assert_eq!(processes::alive(&[pid]).expect("a snapshot"), vec![pid]);

    child.kill().expect("kill the child");
    child.wait().expect("reap the child");

    assert_eq!(
        processes::alive(&[pid]).expect("a snapshot"),
        Vec::<u32>::new()
    );
}

#[test]
fn no_pids_asks_nothing() {
    assert!(
        processes::alive(&[])
            .expect("no snapshot needed")
            .is_empty()
    );
}
