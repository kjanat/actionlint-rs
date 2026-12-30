use std::cell::Cell;
use std::collections::BTreeMap;
use std::hash::Hash;
use std::rc::Rc;

use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_semantic::CallChains;
use actionlint_semantic::MatrixOfJob;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::ScriptEnvironment;
use actionlint_semantic::StepSequenceInvocation;
use actionlint_semantic::StepSite;
use actionlint_semantic::UnavailableReference;
use actionlint_semantic::UsesLocation;
use actionlint_semantic::shells::PossibleStepShell;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::AliasUseSite;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Workflow;

use actionlint_workflow::model_queries::MatrixDomains;

use crate::interface::shared_readings::SharedReadings;
use crate::interface::subject::Callee;
use crate::interface::subject::CalleeAvailability;
use crate::interface::subject::EffectiveSettings;
use crate::interface::subject::Occurrence;
use crate::interface::subject::Preceding;
use crate::interface::subject::Subject;
use crate::runner::ReportedFinding;
use crate::subjects::Expression;
use crate::subjects::ReusableWorkflowCall;

/// A place that keeps GitHub from loading its file, and what is wrong there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadRejection {
    pub location: Location,
    pub message: String,
}

#[derive(Debug, Default)]
pub(crate) struct RuleLoadRejections {
    first_rejection_by_source: BTreeMap<SourceId, LoadRejection>,
}

impl RuleLoadRejections {
    pub(crate) fn add(&mut self, finding: &ReportedFinding<'_>) {
        let diagnostic = &finding.diagnostic;
        if diagnostic.github_rejection() == Some(GithubRejection::Load)
            && !finding.appears_through_another_place()
        {
            let origin = diagnostic.origin();
            let is_the_first = self
                .first_rejection_by_source
                .get(&origin.source)
                .is_none_or(|first| origin.span.start() < first.location.span.start());
            if is_the_first {
                self.first_rejection_by_source.insert(
                    origin.source,
                    LoadRejection {
                        location: origin,
                        message: diagnostic.message().to_owned(),
                    },
                );
            }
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
    load_rejections_reported_by_rules: Rc<RuleLoadRejections>,
    shared_readings: Rc<SharedReadings<'project>>,
}

impl<'project, S: Subject> RuleContext<'project, S> {
    pub(crate) fn new(
        project: &'project Project,
        occurrence: Occurrence<'project, S>,
        load_rejections_reported_by_rules: Rc<RuleLoadRejections>,
        shared_readings: Rc<SharedReadings<'project>>,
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
            shared_readings,
        };
        (occurrence.view, context)
    }

    pub(crate) fn graph(&self) -> &actionlint_semantic::ProjectCallGraph<'project> {
        self.shared_readings.graph()
    }

    pub fn project(&self) -> &'project Project {
        self.project
    }

    /// What the calls of the project lead to, which every occurrence shares.
    pub fn call_chains(&self) -> &CallChains<'project> {
        self.shared_readings.call_chains()
    }

    /// The matrix of a job in the document of the scope, which every rule shares.
    pub fn matrix_of_job(&self, job: &'project Job) -> Rc<MatrixOfJob<'project>> {
        self.shared_readings
            .matrix_of_job(self.scope.document.id(), job)
    }

    /// The matrix domains of a job in the document of the scope, which every rule shares.
    pub fn matrix_domains_of(&self, job: &'project Job) -> Rc<MatrixDomains<'project>> {
        self.shared_readings
            .matrix_domains_of(self.scope.document.id(), job)
    }

    /// The shells under which GitHub can run the script of a step in one of its invocations.
    pub fn possible_shells_in_invocation(
        &self,
        site: &StepSite<'project>,
        invocation: &StepSequenceInvocation<'project>,
    ) -> Vec<PossibleStepShell> {
        site.possible_shells(invocation, self.shared_readings.matrices_of_jobs())
    }

    /// Reads something that several occurrences of the subject need, such as the script that holds
    /// many expressions, once for each key.
    ///
    /// The reading depends on nothing but the key and the project. The rules read each key of a
    /// `Key` and `Reading` pair with the same function.
    pub fn shared_reading<Key: Eq + Hash + 'static, Reading: 'static>(
        &self,
        key: Key,
        read: impl FnOnce() -> Reading,
    ) -> Rc<Reading> {
        self.shared_readings.get_or_read(key, read)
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
        self.preceding.clone()
    }

    pub fn callee(&self) -> Callee<'project, S> {
        self.callee_read.set(true);
        self.callee
    }

    pub(crate) fn calls_behind_read_caller_dependent_values(&self) -> &[UsesLocation] {
        if self.caller_dependent_value_read.get() {
            &self.called_through
        } else {
            &[]
        }
    }

    pub(crate) fn unavailable_callee_if_read(&self) -> Option<&UnavailableReference> {
        if self.callee_read.get() {
            self.callee.unavailable_reference()
        } else {
            None
        }
    }
}

impl<'project> RuleContext<'project, Expression> {
    /// Expressions in a step's own env see only the incoming environment.
    pub fn step_environment(&self, site: StepSite<'project>, local: bool) -> ScriptEnvironment {
        self.caller_dependent_value_read.set(true);
        let graph = self.graph();
        graph
            .step_environments()
            .environment_at(graph, site, &self.called_through, local)
    }
}

impl RuleContext<'_, ReusableWorkflowCall> {
    pub fn first_other_rule_load_rejection_in(
        &self,
        document: &ProjectDocument,
    ) -> Option<LoadRejection> {
        self.load_rejections_reported_by_rules
            .first_rejection_by_source
            .get(&document.id().source())
            .cloned()
    }
}
