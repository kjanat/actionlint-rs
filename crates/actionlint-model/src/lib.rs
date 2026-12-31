#![doc = include_str!("../README.md")]
//! See the [language and execution inventory](crate::coverage) for the evidence behind each representation.
#![forbid(unsafe_code)]

/// Written workflows, jobs, steps, action manifests and their settings.
pub mod declaration;
pub mod deployment;
/// Sources of process variables and expression environment entries, in precedence order.
pub mod environment;
/// Site-specific observations and effects of running steps within one job.
pub mod execution;
/// Expression syntax, evaluation sites, context availability and supplied results.
pub mod expression;
pub mod flow;
pub mod host;
/// Process-local identities for source snapshots, declarations and references.
pub mod identity;
/// Indexes for finding owners, dependencies, references and callers.
pub mod navigation;
mod occurrences;
pub mod property;
pub mod provenance;
/// Requested targets, resolution evidence and bindings at call boundaries.
pub mod reference;
pub mod resources;
/// Correlated circumstances, reusable workflow callers and conditional knowledge.
pub mod scenario;
/// Events, expanded jobs, attempts, limits and scheduling decisions.
pub mod scheduling;
pub mod script;
pub mod security;
pub mod shell;
/// Immutable file snapshots, source coordinates and malformed fragments.
pub mod source;
pub mod timeline;
/// Event-specific filters, schedules and workflow interfaces.
pub mod trigger;
/// Structural checks on supplied declarations, including malformed combinations.
pub mod validation;

// Keep a single import convenient while grouping the API by domain in rustdoc.
#[doc(no_inline)]
pub use declaration::*;
#[doc(no_inline)]
pub use deployment::*;
#[doc(no_inline)]
pub use environment::*;
#[doc(no_inline)]
pub use execution::*;
#[doc(no_inline)]
pub use expression::*;
#[doc(no_inline)]
pub use flow::*;
#[doc(no_inline)]
pub use host::*;
#[doc(no_inline)]
pub use identity::*;
#[doc(no_inline)]
pub use navigation::*;
#[doc(no_inline)]
pub use property::*;
#[doc(no_inline)]
pub use provenance::*;
#[doc(no_inline)]
pub use reference::*;
#[doc(no_inline)]
pub use resources::*;
#[doc(no_inline)]
pub use scenario::*;
#[doc(no_inline)]
pub use scheduling::*;
#[doc(no_inline)]
pub use script::*;
#[doc(no_inline)]
pub use security::*;
#[doc(no_inline)]
pub use shell::*;
#[doc(no_inline)]
pub use source::*;
#[doc(no_inline)]
pub use timeline::*;
#[doc(no_inline)]
pub use trigger::*;
#[doc(no_inline)]
pub use validation::*;

#[cfg(doc)]
#[doc = include_str!("../COVERAGE.md")]
pub mod coverage {}
