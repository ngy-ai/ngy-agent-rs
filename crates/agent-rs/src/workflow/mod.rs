//! Workflow runtime: host-written orchestration behind one tool call, from
//! `agent/workflows/`.
//!
//! A saved workflow is a trusted script that coordinates several focused model
//! calls. The model chooses *which* saved workflow to run and passes arguments;
//! it never submits code. The script decides the steps, so a fixed process does
//! not have to be rebuilt out of conversation turns every time.
//!
//! One concern per module:
//!
//! - [`meta`] / [`registry`]: what a saved workflow is, and the host's catalog;
//! - [`schema`]: validation and JSON extraction for sub-agent answers;
//! - [`store`] / [`journal`]: where a run lives and how a resumed run replays it;
//! - [`primitives`]: `agent` / `parallel` / `pipeline` / `phase` / `log` /
//!   `workflow`;
//! - [`runtime`] / [`task`]: the run envelope and its `workflow` events;
//! - [`builtin`]: the workflows this build ships;
//! - [`runner`]: the provider-backed model-call boundary.

pub mod builtin;
pub mod errors;
pub mod journal;
pub mod meta;
pub mod primitives;
pub mod registry;
pub mod runner;
pub mod runtime;
pub mod schema;
pub mod store;
pub mod task;

pub use errors::WorkflowError;
pub use registry::{SavedWorkflow, WorkflowRegistry};
pub use runner::ProviderAgentRunner;
pub use runtime::{AgentRunner, RunnerOutput, WorkflowRuntime};
