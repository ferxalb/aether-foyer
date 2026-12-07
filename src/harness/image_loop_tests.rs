//! Image attachments through the whole loop with a scripted provider: stored, recorded,
//! sent with the request, and read back verified on a later turn. These prove Foyer's own
//! handling; they say nothing about how a live model reads an image.

use std::sync::Arc;

use serde_json::Value;

use super::fixture_repo::FixtureRepo;
use super::images::{Staged, image_parts};
use super::journal::MemoryJournal;
use super::provider::Cancel;
use super::scripted::{Scripted, answer};
use super::testkit::{ScriptedUser, project};
use super::turn_loop::{Attached, Limits, TurnSetup, run_turn};
use crate::work::blobs::Blobs;
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::Turn;

fn png(seed: u8) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend(13u32.to_be_bytes());
    b.extend(b"IHDR");
    b.extend(30u32.to_be_bytes());
    b.extend(20u32.to_be_bytes());
    b.extend([8, 6, 0, 0, seed]);
    b
}

struct World {
    repo: FixtureRepo,
    provider: Arc<Scripted>,
    blobs: Blobs,
    journal: MemoryJournal,
}

fn world(name: &str, replies: usize) -> World {
    let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
    let store = std::env::temp_dir().join(format!("foyer-{name}-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&store);
    World {
        provider: Arc::new(Scripted::new(
            (0..replies).map(|n| answer(&format!("reply {n}"))).collect(),
        )),
        blobs: Blobs::in_root(&store),
        journal: MemoryJournal::new(WorkSession::new(SessionId(1), project(&repo.root), 0)),
        repo,
    }
}

impl World {
    fn turn(&mut self, text: &str, images: Vec<Staged>) -> Turn {
        let earlier: Vec<Turn> = self
            .journal
            .session
            .steps()
            .iter()
            .filter_map(|s| s.turn().cloned())
            .collect();
        let setup = TurnSetup {
            attachments: Attached {
                images,
                blobs: Some(self.blobs.clone()),
            },
            session: SessionId(1),
            project: project(&self.repo.root),
            step: self.journal.session.next_step_id(),
            text: text.into(),
            provider: self.provider.clone(),
            model: "fixture-model".into(),
            effort: None,
            root: self.repo.root.clone(),
            shell: crate::terminal::posix_sh().into(),
            earlier,
            instructions: Vec::new(),
            limits: Limits::default(),
        };
        let mut user = ScriptedUser::default();
        run_turn(setup, &mut self.journal, &mut user, &Cancel::default()).unwrap();
        self.journal
            .session
            .steps()
            .iter()
            .filter_map(|s| s.turn().cloned())
            .last()
            .unwrap()
    }

    /// The content blocks of the user message that opened request `n` of the whole run.
    fn sent(&self, n: usize) -> Vec<Value> {
        let requests = self.provider.requests();
        let last_user = requests[n]
            .messages
            .iter()
            .rev()
            .find(|m| m["role"] == "user")
            .unwrap();
        last_user["content"].as_array().unwrap().clone()
    }
}

fn images_in(blocks: &[Value]) -> usize {
    blocks.iter().filter(|b| image_parts(b).is_some()).count()
}

fn notes_in(blocks: &[Value]) -> String {
    blocks
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn an_attached_image_is_stored_recorded_and_sent_before_the_instruction() {
    let mut w = world("img-first", 1);
    let staged = Staged::new("shot.png", png(1)).unwrap();
    let turn = w.turn("what is this?", vec![staged.clone()]);
    assert_eq!(turn.images.len(), 1);
    assert_eq!(turn.images[0].sha256, staged.info.sha256);
    assert_eq!(turn.images[0].name, "shot.png");
    assert_eq!(
        w.blobs.get(&staged.info.sha256, staged.info.bytes).unwrap(),
        png(1)
    );
    let blocks = w.sent(0);
    assert_eq!(images_in(&blocks), 1);
    let image_at = blocks.iter().position(|b| image_parts(b).is_some()).unwrap();
    assert_eq!(blocks.last().unwrap()["text"], "what is this?");
    assert!(image_at < blocks.len() - 1, "the image comes before the question");
    assert!(notes_in(&blocks).contains("attached image 1 of 1: \"shot.png\", 30×20 px"));
}

#[test]
fn a_later_turn_sends_the_earlier_image_again_from_the_verified_store() {
    let mut w = world("img-later", 2);
    let staged = Staged::new("a.png", png(2)).unwrap();
    w.turn("look", vec![staged]);
    w.turn("and now?", Vec::new());
    let all: Vec<Value> = w.provider.requests()[1]
        .messages
        .iter()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .collect();
    assert_eq!(images_in(&all), 1, "{all:?}");
}

#[test]
fn a_damaged_stored_image_is_reported_to_the_model_not_sent() {
    let mut w = world("img-damaged", 2);
    let staged = Staged::new("b.png", png(3)).unwrap();
    w.turn("look", vec![staged.clone()]);
    std::fs::write(w.blobs.path(&staged.info.sha256).unwrap(), png(4)).unwrap();
    w.turn("again", Vec::new());
    let all: Vec<Value> = w.provider.requests()[1]
        .messages
        .iter()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .collect();
    assert_eq!(images_in(&all), 0);
    assert!(notes_in(&all).contains("unavailable"));
}

#[test]
fn a_turn_without_images_sends_exactly_what_it_always_did() {
    let mut w = world("img-none", 1);
    let turn = w.turn("hello", Vec::new());
    assert!(turn.images.is_empty());
    let blocks = w.sent(0);
    assert_eq!(images_in(&blocks), 0);
    assert!(!notes_in(&blocks).contains("attached image"));
}
