use crate::*;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Host {
    #[default]
    Default,
    SelfHosted,
    Http(String),
    Https(String),
}

/// The request survives resolution, including a subdirectory and a floating ref.
#[derive(Debug)]
pub struct RepositoryRef {
    pub repository: Arc<Repository>,
    pub path: String,
    pub revision: RevisionRequest,
}

impl RepositoryRef {
    pub fn new(owner: &str, name: &str, path: &str, revision: RevisionRequest) -> Self {
        Self {
            repository: Arc::new(Repository {
                host: Host::Default,
                owner: owner.into(),
                name: name.into(),
            }),
            path: path.into(),
            revision,
        }
    }
}

#[derive(Debug)]
pub enum ActionRef {
    /// Relative to the checked-out workspace, including Windows spelling.
    Workspace(String),
    /// Relative to the workflow repository at the workflow revision (`$/`).
    SelfRepository(String),
    Repository(RepositoryRef),
    Dynamic(Expression),
}

#[derive(Debug)]
pub enum WorkflowRef {
    /// Both `./` and `$/` refer to the caller's repository for workflow calls.
    SelfRepository(String),
    Repository(RepositoryRef),
    Dynamic(Expression),
}

/// An inaccessible repository provides no evidence that a revision is missing.
#[derive(Debug)]
pub enum Resolution<T> {
    Unresolved,
    Dynamic,
    MissingRepository,
    InaccessibleRepository,
    MissingRevision,
    RevisionOnly(Arc<Revision>),
    MissingFile { revision: Option<Arc<Revision>> },
    Unavailable(RemoteFailure),
    Invalid(Fragment),
    Resolved(Arc<T>),
}

#[derive(Debug)]
pub enum RemoteFailure {
    Offline,
    RateLimited,
    Transport(String),
    UnsupportedHost,
}

pub trait Callable {
    type Reference: std::fmt::Debug;
    type Inputs: std::fmt::Debug + Default;
}

impl Callable for Action {
    type Reference = ActionRef;
    type Inputs = Setting<Mapping>;
}
impl Callable for Workflow {
    type Reference = WorkflowRef;
    type Inputs = Mapping;
}

/// An invocation declaration, shared by its eventual executions.
#[derive(Debug)]
pub struct Call<T: Callable> {
    pub uses: Located<T::Reference>,
    pub resolution: Resolution<T>,
    pub inputs: T::Inputs,
}

impl<T: Callable> Call<T> {
    pub fn new(uses: Located<T::Reference>) -> Self {
        Self {
            uses,
            resolution: Resolution::Unresolved,
            inputs: T::Inputs::default(),
        }
    }
    pub fn resolved(uses: Located<T::Reference>, target: Arc<T>) -> Self {
        Self {
            resolution: Resolution::Resolved(target),
            ..Self::new(uses)
        }
    }
    pub fn target(&self) -> Option<&T> {
        if let Resolution::Resolved(target) = &self.resolution {
            Some(target)
        } else {
            None
        }
    }
}

/// A dependency preserves its spelling even when the target is missing or ambiguous.
#[derive(Debug)]
pub enum Need {
    Job(JobId),
    Missing,
    Ambiguous(Vec<JobId>),
    Invalid(SyntaxProblem),
}

/// A successful read binds to a declaration. The output itself can be dynamic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepOutputRef {
    pub step: StepId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobOutputRef {
    pub job: JobId,
    pub name: String,
}

impl<T> Resolution<T> {
    pub fn target(&self) -> Option<&T> {
        match self {
            Self::Resolved(target) => Some(target),
            Self::Unresolved
            | Self::Dynamic
            | Self::MissingRepository
            | Self::InaccessibleRepository
            | Self::MissingRevision
            | Self::RevisionOnly(_)
            | Self::MissingFile { .. }
            | Self::Unavailable(_)
            | Self::Invalid(_) => None,
        }
    }
}

/// Selection of an action for one workspace at a particular call site.
/// A recursive reference retains the matching manifest but has no child execution.
#[derive(Clone, Copy, Debug)]
pub enum ActionSelection<'a> {
    Selected(&'a Resolution<Action>),
    Recursive(&'a Action),
}

impl<'a> Site<'a> {
    pub fn action_selection(&self) -> Option<ActionSelection<'a>> {
        self.selection
    }
    pub fn action(&self) -> Option<&'a Action> {
        match self.selection? {
            ActionSelection::Selected(r) => r.target(),
            ActionSelection::Recursive(_) => None,
        }
    }
    pub fn composite(&self) -> Option<&'a [Step]> {
        match &self.action()?.runs {
            ActionKind::Composite { steps, .. } => Some(steps.steps()),
            ActionKind::JavaScript { .. }
            | ActionKind::Docker { .. }
            | ActionKind::Plugin { .. }
            | ActionKind::Invalid(_) => None,
        }
    }
    pub fn input(&self, name: &str) -> Option<Argument<'a, ActionInput>> {
        let StepKind::Uses { action, .. } = &self.step.kind else {
            return None;
        };
        crate::declaration::action_argument(&self.action()?.inputs, &action.inputs, name)
    }
}

impl<'a> JobInstance<'a> {
    pub fn workflow_resolution(self) -> Option<&'a Resolution<Workflow>> {
        let JobKind::Call { workflow, .. } = &self.job().kind else {
            return None;
        };
        Some(
            self.attempt()
                .workflow
                .as_ref()
                .unwrap_or(&workflow.resolution),
        )
    }

    /// Retains the exact call job (including its matrix row and attempt) in
    /// downstream scenarios. Recursive calls can be inspected without expanding.
    pub fn invocation(self) -> Result<Caller<'a>, InvocationError> {
        let resolution = self.workflow_resolution().ok_or(InvocationError::NotCall)?;
        let target = resolution.target().ok_or(InvocationError::Unresolved)?;
        if target.key() == self.workflow().key()
            || self
                .scenario()
                .caller
                .into_iter()
                .flat_map(Caller::chain)
                .any(|parent| parent.workflow().key() == target.key())
        {
            return Err(InvocationError::Recursive);
        }
        if target.contract().is_none() {
            return Err(InvocationError::MissingContract);
        }
        if !self.can_start() {
            return Err(if self.startup_failed() {
                InvocationError::FailedBeforeStart
            } else {
                InvocationError::Skipped
            });
        }
        Ok(Caller::from_instance(self, target))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationError {
    NotCall,
    Unresolved,
    MissingContract,
    Recursive,
    FailedBeforeStart,
    Skipped,
}
