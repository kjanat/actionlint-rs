use actionlint_source_text::Span;

use crate::model::action_manifest::ActionManifest;
use crate::model::execution_settings::{
    CacheMode, Concurrency, Defaults, EnvironmentVariables, Permissions,
};
use crate::model::jobs::{Job, Jobs};
use crate::model::positions::{AliasUseSite, UnrecognizedContent};
use crate::model::source_values::{Spanned, Templated};
use crate::model::steps::{Step, StepSequenceItem};
use crate::model::triggers::Triggers;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    Workflow,
    ActionManifest,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Document {
    WorkflowFile(Workflow),
    ActionManifestFile(ActionManifest),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Workflow {
    pub span: Span,
    pub alias_uses: Vec<AliasUseSite>,
    pub name: Option<Spanned<String>>,
    pub description: Option<Spanned<String>>,
    pub run_name: Option<Templated<String>>,
    pub triggers: Option<Triggers>,
    pub defaults: Option<Defaults>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub permissions: Option<Permissions>,
    pub concurrency: Option<Concurrency>,
    pub cache_mode: Option<Spanned<CacheMode>>,
    pub jobs: Option<Jobs>,
    pub unrecognized: UnrecognizedContent,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepSequenceOwner<'model> {
    Job {
        workflow: &'model Workflow,
        job: &'model Job,
    },
    CompositeAction {
        manifest: &'model ActionManifest,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepSequence<'model> {
    pub owner: StepSequenceOwner<'model>,
    pub items: StepSequenceItems<'model>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepSequenceItems<'model> {
    WithParallelGroups(&'model [StepSequenceItem]),
    StepsOnly(&'model [Step]),
}
