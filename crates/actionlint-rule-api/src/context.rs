use actionlint_project_model::{Project, ProjectDocument, ReferenceUnavailability};
use actionlint_workflow_model::{ActionManifest, AliasUseSite, Job, StepSequenceOwner, Workflow};

use crate::subject::{Callee, EffectiveSettings, Occurrence, Preceding, Subject};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScopeOwner<'project> {
    DocumentFile,
    Workflow {
        workflow: &'project Workflow,
    },
    Job {
        workflow: &'project Workflow,
        job: &'project Job,
    },
    Steps(StepSequenceOwner<'project>),
    ActionManifest {
        manifest: &'project ActionManifest,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scope<'project> {
    pub document: &'project ProjectDocument,
    pub owner: ScopeOwner<'project>,
    pub alias_uses: &'project [AliasUseSite],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Resolution<'project, T> {
    Resolved(&'project T),
    DependsOnCallerCheckout,
    Unavailable(&'project ReferenceUnavailability),
    Unresolved,
}

impl<T> Clone for Resolution<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Resolution<'_, T> {}

pub struct RuleContext<'project, S: Subject> {
    project: &'project Project,
    scope: Scope<'project>,
    inherited: S::Inherited<'project>,
    preceding: S::Preceding<'project>,
    callee: S::Callee<'project>,
}

impl<'project, S: Subject> RuleContext<'project, S> {
    pub(crate) fn new(
        project: &'project Project,
        occurrence: Occurrence<'project, S>,
    ) -> (S::View<'project>, Self) {
        let context = Self {
            project,
            scope: occurrence.scope,
            inherited: occurrence.inherited,
            preceding: occurrence.preceding,
            callee: occurrence.callee,
        };
        (occurrence.view, context)
    }

    pub fn project(&self) -> &'project Project {
        self.project
    }

    pub fn scope(&self) -> &Scope<'project> {
        &self.scope
    }

    pub fn inherited(&self) -> &EffectiveSettings<'project, S> {
        &self.inherited
    }

    pub fn preceding(&self) -> Preceding<'project, S> {
        self.preceding
    }

    pub fn callee(&self) -> Callee<'project, S> {
        self.callee
    }
}
