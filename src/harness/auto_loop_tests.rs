//! Auto mode through the whole loop: a safe edit runs on auto mode's authority without asking,
//! a push still asks (with the reason shown), and with auto mode off both ask as before.

use serde_json::json;

use super::loop_tests::{edit_call, go_with, outcome};
use super::scripted::{answer, tools};
use super::testkit::{Answer, ScriptedUser};
use super::turn_loop::Limits;
use crate::work::turn::CallState;
use crate::work::turn_event::{Authority, Outcome};

fn push() -> (&'static str, &'static str, serde_json::Value) {
    ("p1", "run_command", json!({"command": "git push origin main"}))
}

#[test]
fn auto_mode_runs_safe_edits_and_still_asks_before_pushing() {
    let replies = vec![tools("", &[edit_call()]), tools("", &[push()]), answer("Done.")];
    let limits = Limits {
        auto: true,
        ..Limits::default()
    };
    let user = ScriptedUser::new(vec![Answer::Decline]);
    let (r, _, repo) = go_with("auto-mode", replies, user, limits);
    assert_eq!(outcome(&r), Outcome::Completed);
    let t = r.turn();
    assert_eq!(
        t.calls[0].state,
        CallState::Done {
            authority: Authority::Auto,
            ok: true
        }
    );
    let math = std::fs::read_to_string(repo.root.join("lib/math.sh")).unwrap();
    assert!(math.contains("$1 + $2"));
    assert_eq!(r.user.asked.len(), 1, "only the push asks");
    assert_eq!(r.user.asked[0].0, t.calls[1].call);
    assert!(t.calls[1].preview.as_deref().unwrap().contains("Auto mode asks: `git`"));
    assert_eq!(t.calls[1].state, CallState::Declined);
}

#[test]
fn with_auto_mode_off_every_edit_still_asks() {
    let replies = vec![tools("", &[edit_call()]), answer("Done.")];
    let user = ScriptedUser::new(vec![Answer::Allow]);
    let (r, _, _) = go_with("auto-off", replies, user, Limits::default());
    assert_eq!(r.user.asked.len(), 1);
    assert_eq!(
        r.turn().calls[0].state,
        CallState::Done {
            authority: Authority::User,
            ok: true
        }
    );
}
