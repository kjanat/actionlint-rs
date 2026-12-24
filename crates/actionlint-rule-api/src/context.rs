use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use actionlint_diagnostic::{Diagnostic, GithubRejection, Location};
use actionlint_project_model::{Project, ProjectDocument, UnavailableReference, UsesLocation};
use actionlint_source_text::SourceId;
use actionlint_workflow_documents::model::{
    ActionManifest, AliasUseSite, Job, StepSequenceOwner, Workflow,
};

use crate::subject::{
    Callee, CalleeAvailability, EffectiveSettings, Occurrence, Preceding, Subject,
};
use crate::subjects::reusable_workflow_call::ReusableWorkflowCall;

#[derive(Debug, Default)]
pub(crate) struct LoadRejectionsReportedByRules {
    first_rejection_by_source: BTreeMap<SourceId, Location>,
}

impl LoadRejectionsReportedByRules {
    pub(crate) fn of_findings(findings: &[Diagnostic]) -> Self {
        let mut first_rejection_by_source: BTreeMap<SourceId, Location> = BTreeMap::new();
        for finding in findings.iter().filter(|finding| {
            finding.github_rejection() == Some(GithubRejection::WhenGithubLoadsTheFile)
                && finding.reported_through().is_empty()
        }) {
            let origin = finding.origin();
            first_rejection_by_source
                .entry(origin.source)
                .and_modify(|first| {
                    if origin.span.start() < first.span.start() {
                        *first = origin;
                    }
                })
                .or_insert(origin);
        }
        Self {
            first_rejection_by_source,
        }
    }
}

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
    Unavailable(&'project UnavailableReference),
    Unresolved,
}

impl<T> Clone for Resolution<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Resolution<'_, T> {}

impl<T> CalleeAvailability for Resolution<'_, T> {
    fn unavailable_reference(&self) -> Option<&UnavailableReference> {
        match self {
            Self::Unavailable(unavailable) => Some(unavailable),
            Self::Resolved(_) | Self::DependsOnCallerCheckout | Self::Unresolved => None,
        }
    }
}

pub struct RuleContext<'project, S: Subject> {
    project: &'project Project,
    scope: Scope<'project>,
    inherited: S::Inherited<'project>,
    preceding: S::Preceding<'project>,
    callee: S::Callee<'project>,
    callee_read: Cell<bool>,
    called_through: Vec<UsesLocation>,
    caller_dependent_value_read: Cell<bool>,
    load_rejections_reported_by_rules: Rc<LoadRejectionsReportedByRules>,
}

impl<'project, S: Subject> RuleContext<'project, S> {
    pub(crate) fn new(
        project: &'project Project,
        occurrence: Occurrence<'project, S>,
        load_rejections_reported_by_rules: Rc<LoadRejectionsReportedByRules>,
    ) -> (S::View<'project>, Self) {
        let context = Self {
            project,
            scope: occurrence.scope,
            inherited: occurrence.inherited,
            preceding: occurrence.preceding,
            callee: occurrence.callee,
            callee_read: Cell::new(false),
            called_through: occurrence.called_through,
            caller_dependent_value_read: Cell::new(false),
            load_rejections_reported_by_rules,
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
        self.caller_dependent_value_read.set(true);
        &self.inherited
    }

    pub fn preceding(&self) -> Preceding<'project, S> {
        self.caller_dependent_value_read.set(true);
        self.preceding
    }

    pub fn callee(&self) -> Callee<'project, S> {
        self.callee_read.set(true);
        self.callee
    }

    pub(crate) fn calls_behind_caller_dependent_values_that_were_read(&self) -> &[UsesLocation] {
        if self.caller_dependent_value_read.get() {
            &self.called_through
        } else {
            &[]
        }
    }

    pub(crate) fn unavailable_callee_that_was_read(&self) -> Option<&UnavailableReference> {
        if self.callee_read.get() {
            self.callee.unavailable_reference()
        } else {
            None
        }
    }
}

impl RuleContext<'_, ReusableWorkflowCall> {
    pub fn first_load_rejection_that_another_rule_reports_in(
        &self,
        document: &ProjectDocument,
    ) -> Option<Location> {
        self.load_rejections_reported_by_rules
            .first_rejection_by_source
            .get(&document.id().source())
            .copied()
    }
}
