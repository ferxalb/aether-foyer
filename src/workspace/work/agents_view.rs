//! The agents a turn started, as one quiet section of the log: who started whom (indentation),
//! the model each runs on, its task, how it stands and what it reported. It is derived only
//! from the turn's recorded `agent.spawned` and `agent.ended` events, so it costs nothing while
//! agents are idle, survives a restart and never invents a state.
//!
//! An agent's "done" is the agent's own report. Foyer does not call it verified: only what a
//! recorded call did (an edit written, a command's exit status) says something about the work.

use gpui_kit::{
    Context, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};

use super::WorkSurface;
use super::view::mono;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::session::{SessionId, Step};
use crate::work::turn::{AgentRun, Turn};
use crate::work::turn_event::Outcome;

/// Columns of a task or a report shown on its line; the full text is in the call inspector.
const SHOWN: usize = 140;

/// How an agent stands, in words that do not claim more than the record says.
pub(super) fn standing(run: &AgentRun, turn_live: bool) -> (SharedString, Outcome, bool) {
    match &run.end {
        None if turn_live => ("Running".into(), Outcome::Completed, true),
        None => ("Unfinished".into(), Outcome::Interrupted, false),
        Some(end) => {
            let label = match end.outcome {
                Outcome::Completed => "Reported done (unverified)",
                Outcome::Failed => "Failed",
                Outcome::Cancelled => "Stopped",
                Outcome::BudgetExhausted => "Limit reached",
                Outcome::Interrupted => "Interrupted",
            };
            (label.into(), end.outcome, false)
        }
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut out: String = line.trim().chars().take(SHOWN).collect();
    if line.trim().chars().count() > SHOWN {
        out.push('…');
    }
    out
}

impl WorkSurface {
    pub(super) fn render_agents(
        &self,
        session: SessionId,
        step: &Step,
        turn: &Turn,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let live = self.turn_active(session);
        let running = turn.agents.iter().filter(|a| a.running() && live).count();
        let charged: u32 = turn
            .agents
            .iter()
            .filter_map(|a| a.end.as_ref())
            .map(|e| e.requests)
            .sum();
        let head = format!(
            "{} agent(s) started · {running} running · {charged} model request(s) by agents",
            turn.agents.len()
        );
        let rows = turn
            .agents
            .iter()
            .map(|run| self.render_agent(session, step, run, live, theme, cx));
        div()
            .ml(px(24.))
            .flex()
            .flex_col()
            .gap(theme.space(1.5))
            .child(
                div()
                    .text_size(theme.text(11.))
                    .text_color(theme.colors.muted_foreground)
                    .child(head),
            )
            .children(rows)
    }

    fn render_agent(
        &self,
        session: SessionId,
        step: &Step,
        run: &AgentRun,
        live: bool,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let c = &theme.colors;
        let (label, outcome, running) = standing(run, live);
        let color = match outcome {
            _ if running => c.foreground,
            Outcome::Failed => c.destructive,
            Outcome::BudgetExhausted | Outcome::Interrupted => c.warning,
            _ => c.muted_foreground,
        };
        let who = if run.model.is_empty() {
            format!("a{}", run.agent)
        } else {
            format!("a{} · {}", run.agent, run.model)
        };
        let (step_id, agent) = (step.id, run.agent);
        let stop = running.then(|| {
            div()
                .debug_selector(move || format!("work-agent-stop-{step_id}-{agent}"))
                .child(
                    Button::new(("work-agent-stop", step_id as usize * 1000 + agent as usize))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .aria_label("Stop this agent and the agents it started")
                        .label("Stop")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stop_agent(session, agent, cx);
                        })),
                )
        });
        let reported = run
            .end
            .as_ref()
            .map(|e| first_line(&e.result))
            .filter(|t| !t.is_empty())
            .map(|t| {
                div()
                    .truncate()
                    .text_size(theme.text(11.))
                    .text_color(c.muted_foreground)
                    .child(format!("Reported: {t}"))
            });
        let line = div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(12.))
            .child(
                mono(div(), theme)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(c.foreground)
                    .child(format!("{who} · {}", first_line(&run.task))),
            )
            .child(div().flex_none().text_color(color).child(label))
            .children(stop);
        div()
            .ml(px(16. * run.depth.saturating_sub(1) as f32))
            .flex()
            .flex_col()
            .gap(theme.space(0.5))
            .child(line)
            .children(reported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::turn::AgentEnd;
    use crate::work::turn_event::Usage;

    fn run(end: Option<Outcome>) -> AgentRun {
        AgentRun {
            agent: 1,
            parent: 0,
            depth: 1,
            call: 1,
            task: "look".into(),
            model: "m".into(),
            end: end.map(|outcome| AgentEnd {
                outcome,
                reason: String::new(),
                result: "found".into(),
                requests: 1,
                calls: 0,
                output_tokens: 1,
                usage: Usage::default(),
            }),
        }
    }

    #[test]
    fn a_completed_agent_is_only_reported_done() {
        let (label, _, running) = standing(&run(Some(Outcome::Completed)), true);
        assert_eq!(label.as_ref(), "Reported done (unverified)");
        assert!(!running);
        assert!(
            standing(&run(None), true).2,
            "running while the turn is live"
        );
        let (label, _, running) = standing(&run(None), false);
        assert_eq!((label.as_ref(), running), ("Unfinished", false));
    }

    #[test]
    fn long_text_is_cut_to_one_line() {
        let text = format!("first\n{}", "x".repeat(300));
        assert_eq!(first_line(&text), "first");
        assert!(first_line(&"y".repeat(300)).ends_with('…'));
    }
}
