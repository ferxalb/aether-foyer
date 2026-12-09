//! The agent harness (milestone 003): providers, context, tools, policy and the turn loop.
//! Nothing here depends on GPUI; the workspace drives it from a background thread and the
//! evaluation runner drives it directly.

pub mod accounting;
pub mod agents;
pub mod anthropic;
pub mod auto;
mod authorized;
pub mod calls;
pub mod context;
pub mod context_window;
mod deadline;
pub mod eval;
pub mod execute;
pub mod fixture_repo;
pub mod footprint;
pub mod images;
pub mod journal;
pub mod openai;
pub mod parallel;
pub mod policy;
mod projector;
pub mod provider;
pub mod remote;
pub mod replay;
mod response;
mod retention;
pub mod scripted;
pub mod testkit;
pub mod tools;
pub mod turn_loop;

#[cfg(test)]
mod accounting_tests;
#[cfg(test)]
mod auto_loop_tests;
#[cfg(test)]
mod compaction_tests;
#[cfg(test)]
mod deadline_perf;
#[cfg(test)]
mod deadline_tests;
#[cfg(test)]
mod image_loop_tests;
#[cfg(test)]
mod loop_bounds_tests;
#[cfg(test)]
mod loop_tests;
#[cfg(test)]
mod parallel_tests;
#[cfg(test)]
mod prefix_check;
#[cfg(test)]
mod prefix_tests;
#[cfg(test)]
mod projector_tests;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod reasoning_lab;
#[cfg(test)]
mod reasoning_tests;
#[cfg(test)]
mod reasoning_window_tests;
#[cfg(test)]
mod retention_tests;
