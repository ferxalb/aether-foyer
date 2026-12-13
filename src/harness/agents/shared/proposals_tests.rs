//! The proposal book: conflicts, staleness, ordering and outcomes, with no tree and no threads.

use std::path::PathBuf;

use super::proposals::{Book, Prints};
use crate::harness::tools::coord::MAX_PROPOSALS;
use crate::harness::tools::edit::PreparedEdit;
use crate::work::turn::CallState;
use crate::work::turn_event::Authority;

fn edit(path: &str, before: &str) -> PreparedEdit {
    PreparedEdit {
        path: path.into(),
        file: PathBuf::from(path),
        before: Some(before.into()),
        after: String::new(),
        diff: "-a\n+b\n".into(),
    }
}

fn prints(entries: &[(&str, &str)]) -> Prints {
    entries
        .iter()
        .map(|(p, f)| (p.to_string(), Ok(Some(f.to_string()))))
        .collect()
}

const DONE: CallState = CallState::Done {
    authority: Authority::User,
    ok: true,
};

#[test]
fn two_edits_to_one_file_conflict_and_only_the_first_applied_survives() {
    let mut b = Book::default();
    let (p1, none) = b
        .submit_edit(1, "", &edit("a.rs", "f1"), ("x", "y"))
        .unwrap();
    assert!(none.is_empty());
    let (p2, clash) = b
        .submit_edit(2, "", &edit("a.rs", "f1"), ("x", "z"))
        .unwrap();
    assert_eq!(clash, [p1]);
    assert!(
        b.submit_edit(3, "", &edit("a.rs", "f1"), ("x", "y"))
            .is_err()
    );
    assert!(b.check(p2, &prints(&[("a.rs", "f1")])).is_ok());
    b.settle(p1, &DONE);
    let why = b.check(p2, &prints(&[("a.rs", "f2")])).err().unwrap();
    assert!(
        why.contains("stale") && why.contains("p1 changed a.rs"),
        "{why}"
    );
    assert!(b.render(&prints(&[("a.rs", "f2")])).contains("p2 · STALE"));
}

#[test]
fn a_file_changed_by_anyone_makes_its_proposals_stale_and_a_missing_one_cannot_be_checked() {
    let mut b = Book::default();
    let (p, _) = b
        .submit_edit(1, "", &edit("a.rs", "f1"), ("x", "y"))
        .unwrap();
    assert!(
        b.check(p, &prints(&[("a.rs", "other")]))
            .unwrap_err()
            .contains("a.rs changed")
    );
    assert!(
        b.check(p, &Prints::new())
            .unwrap_err()
            .contains("not checked")
    );
}

#[test]
fn a_command_waits_only_for_what_it_lists() {
    let mut b = Book::default();
    let (e1, _) = b
        .submit_edit(1, "", &edit("a.rs", "f1"), ("x", "y"))
        .unwrap();
    let (e2, _) = b
        .submit_edit(1, "", &edit("b.rs", "g1"), ("x", "y"))
        .unwrap();
    let listed = b.submit_command(1, "", ("sh test.sh", 60), &[e1]).unwrap();
    let unlisted = b.submit_command(1, "", ("sh other.sh", 60), &[]).unwrap();
    let fresh = prints(&[("a.rs", "f1"), ("b.rs", "g1")]);
    b.settle(e1, &DONE);
    assert!(b.check(listed, &fresh).is_ok());
    let why = b.check(unlisted, &fresh).unwrap_err();
    assert!(why.contains("p1 was applied after p4"), "{why}");
    b.settle(e2, &DONE);
    assert!(
        b.check(listed, &fresh)
            .unwrap_err()
            .contains("p2 was applied")
    );
    assert!(b.submit_command(1, "", ("x", 1), &[99]).is_err());
}

#[test]
fn outcomes_decide_what_can_be_tried_again() {
    let mut b = Book::default();
    let (e, _) = b
        .submit_edit(1, "", &edit("a.rs", "f1"), ("x", "y"))
        .unwrap();
    let c = b.submit_command(1, "", ("sh t.sh", 60), &[]).unwrap();
    let fresh = prints(&[("a.rs", "f1")]);
    let failed = CallState::Done {
        authority: Authority::User,
        ok: false,
    };
    b.settle(e, &failed);
    assert!(b.check(e, &fresh).is_ok(), "a failed edit wrote nothing");
    b.settle(c, &failed);
    assert!(
        b.check(c, &fresh).unwrap_err().contains("applied"),
        "a command that ran stays run"
    );
    b.settle(e, &CallState::Declined);
    assert!(b.check(e, &fresh).unwrap_err().contains("declined"));
    let (e2, _) = b
        .submit_edit(1, "", &edit("c.rs", "h1"), ("x", "y"))
        .unwrap();
    b.settle(e2, &CallState::Unknown("crash".into()));
    assert!(
        b.check(e2, &prints(&[("c.rs", "h1")]))
            .unwrap_err()
            .contains("unknown")
    );
    assert!(b.reject(e2, "no").is_err());
}

#[test]
fn the_book_is_bounded_and_rejection_is_final() {
    let mut b = Book::default();
    for i in 0..MAX_PROPOSALS {
        let command = format!("echo {i}");
        b.submit_command(1, "", (command.as_str(), 5), &[]).unwrap();
    }
    assert!(b.submit_command(1, "", ("echo more", 5), &[]).is_err());
    b.reject(1, "not needed").unwrap();
    assert!(b.reject(1, "again").is_err());
    assert!(b.check(1, &Prints::new()).unwrap_err().contains("rejected"));
    assert_eq!(b.pending_paths(), Vec::<String>::new());
}

#[test]
fn only_an_applied_and_successful_proposal_confirms() {
    let mut b = Book::default();
    let (e, _) = b
        .submit_edit(1, "", &edit("a.rs", "f1"), ("x", "y"))
        .unwrap();
    let c = b.submit_command(1, "", ("sh t.sh", 60), &[]).unwrap();
    assert!(b.confirmed(e).is_err(), "pending");
    b.settle(e, &DONE);
    assert!(b.confirmed(e).is_ok());
    b.settle(
        c,
        &CallState::Done {
            authority: Authority::User,
            ok: false,
        },
    );
    assert!(b.confirmed(c).is_err(), "it ran, and failed");
    assert!(b.confirmed(99).is_err());
}
