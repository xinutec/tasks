//! Waking a blocked session (the user: *"a way to be notified of a task being
//! closed so they can continue working"*; see `tasks::wait`). Tested: whether the
//! wait ends, and what the session is told.

use std::time::Duration;

use tasks::tasks::types::{Status, TaskId};
use tasks::tasks::wait::{self, Verdict};

/// The bug this exists to prevent, and it is one line of shell away from
/// being written by every session that rolls its own loop: `status != "open"`
/// reads a blocker somebody has PICKED UP as a blocker that is gone.
#[test]
fn a_blocker_being_worked_on_is_still_a_blocker() {
    assert_eq!(
        wait::verdict(&[(TaskId(1350), Status::Doing)]),
        Verdict::Waiting(vec![TaskId(1350)])
    );
}

#[test]
fn an_open_blocker_keeps_the_wait_going() {
    assert_eq!(
        wait::verdict(&[(TaskId(884), Status::Done), (TaskId(1350), Status::Open)]),
        Verdict::Waiting(vec![TaskId(1350)])
    );
}

#[test]
fn every_blocker_finished_ends_the_wait() {
    assert_eq!(
        wait::verdict(&[(TaskId(884), Status::Done), (TaskId(1350), Status::Done)]),
        Verdict::Done
    );
}

/// `drop` means the problem was NOT fixed; a waiter treating it as `done`
/// tells the woken session the opposite of what happened.
#[test]
fn a_dropped_blocker_ends_the_wait_but_not_as_done() {
    assert_eq!(
        wait::verdict(&[(TaskId(1350), Status::Dropped)]),
        Verdict::Dropped(vec![TaskId(1350)])
    );
}

#[test]
fn one_dropped_among_finished_ones_still_names_itself() {
    assert_eq!(
        wait::verdict(&[
            (TaskId(884), Status::Done),
            (TaskId(1350), Status::Dropped),
            (TaskId(1351), Status::Done),
        ]),
        Verdict::Dropped(vec![TaskId(1350)])
    );
}

/// Waiting reports what is still outstanding rather than just that something is:
/// this string is what the session reads when it eventually gives up.
#[test]
fn waiting_names_all_the_outstanding_ones() {
    assert_eq!(
        wait::verdict(&[
            (TaskId(884), Status::Open),
            (TaskId(1350), Status::Done),
            (TaskId(1351), Status::Doing),
        ]),
        Verdict::Waiting(vec![TaskId(884), TaskId(1351)])
    );
}

/// Nothing to wait for is not a successful wait: it would fall through to
/// "every blocker finished", so the CLI refuses it at the argument.
#[test]
fn naming_no_task_is_refused_at_the_argument() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_task"))
        .arg("wait")
        .output()
        .expect("running the CLI");
    assert!(!out.status.success(), "`task wait` with no id was accepted");
}

/// The first minute is cheap and the days after it are not: a blocker closed
/// while somebody is still at the keyboard should wake the session in seconds,
/// and one closed tomorrow can afford a slow poll.
#[test]
fn the_poll_is_eager_at_first_and_lazy_afterwards() {
    assert!(wait::interval(Duration::from_secs(0)) <= Duration::from_secs(5));
    assert!(wait::interval(Duration::from_secs(30)) <= Duration::from_secs(5));
    assert!(wait::interval(Duration::from_secs(600)) >= Duration::from_secs(30));
    assert_eq!(
        wait::interval(Duration::from_secs(86_400)),
        wait::interval(Duration::from_secs(600)),
        "the lazy interval is a ceiling, not a ramp that keeps growing"
    );
}

/// What the woken session reads: which task, and how it ended.
#[test]
fn the_verdict_says_which_task_and_how_it_ended() {
    let said = wait::said(&Verdict::Done, &[TaskId(1350)]);
    assert!(said.contains("1350"), "the id is missing: {said}");

    let said = wait::said(&Verdict::Dropped(vec![TaskId(1350)]), &[TaskId(1350)]);
    assert!(said.contains("1350"), "the id is missing: {said}");
    assert!(
        said.contains("dropped"),
        "nothing says the work was not done: {said}"
    );
    // The one id it has, said once. `#1350 closed, but #1350 was dropped` is
    // both ends of the same fact, and the woken session reads this first.
    assert_eq!(
        said.matches("#1350").count(),
        1,
        "the only task is named twice: {said}"
    );

    // With more than one there are two facts, and both belong in the sentence.
    let said = wait::said(
        &Verdict::Dropped(vec![TaskId(1350)]),
        &[TaskId(884), TaskId(1350)],
    );
    assert!(
        said.contains("884") && said.contains("1350"),
        "a mixed ending must say what closed and what was dropped: {said}"
    );

    let said = wait::said(
        &Verdict::Waiting(vec![TaskId(884), TaskId(1351)]),
        &[TaskId(884), TaskId(1350), TaskId(1351)],
    );
    assert!(
        said.contains("884") && said.contains("1351"),
        "giving up must name what is still open: {said}"
    );
}
