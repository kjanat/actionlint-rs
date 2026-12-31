use crate::*;

/// Structural conflicts between otherwise individually representable fields.
/// The declaration remains inspectable on error.
#[derive(Debug)]
pub enum DeclarationError<'a> {
    QueueAndCancel {
        queue: &'a Span,
        cancel: &'a Span,
    },
    WrongActivity {
        event: EventKind,
        activity: &'a Located<Activity>,
    },
    ParallelField {
        group: StepId,
        field: &'static str,
        source: &'a Span,
    },
    ForeignDependency {
        job: JobId,
        reference: &'a Located<Need>,
        target: JobId,
    },
    MissingRunnerSelection(&'a Span),
    EmptyRunnerSelection(&'a Span),
    InvalidDependency(&'a Located<Need>),
    EmptyWait(&'a Span),
    Invalid(&'a Fragment),
}

impl Concurrency {
    /// Computed cancellation can be legal or illegal depending on the result.
    /// Only a literal contradiction can be rejected at declaration time.
    pub fn validate(&self) -> Result<(), DeclarationError<'_>> {
        if let Self::Configured {
            cancel_in_progress: Some(cancel),
            queue: Some(queue),
            ..
        } = self
            && matches!(queue.value, Setting::Literal(Queue::Max))
            && matches!(cancel.value, Setting::Literal(true))
        {
            return Err(DeclarationError::QueueAndCancel {
                queue: &queue.span,
                cancel: &cancel.span,
            });
        }
        Ok(())
    }
}

impl Step {
    pub fn validate(&self) -> Result<(), DeclarationError<'_>> {
        if let Some(fragment) = self.rejected.first() {
            return Err(DeclarationError::Invalid(fragment));
        }
        match &self.kind {
            StepKind::Parallel(group) => {
                for (field, source) in [
                    ("id", self.id.as_ref().map(|id| &id.span)),
                    ("name", self.name.as_ref().map(|name| &name.span)),
                    (
                        "continue-on-error",
                        self.continue_on_error.as_ref().map(|c| &c.span),
                    ),
                ] {
                    if let Some(source) = source {
                        return Err(DeclarationError::ParallelField {
                            group: self.key(),
                            field,
                            source,
                        });
                    }
                }
                for member in group.steps() {
                    member.validate()?;
                }
            }
            StepKind::Wait(WaitTargets::Many(ids)) if ids.is_empty() => {
                return Err(DeclarationError::EmptyWait(&self.span));
            }
            StepKind::Invalid(fragment) => return Err(DeclarationError::Invalid(fragment)),
            StepKind::Wait(_)
            | StepKind::Cancel(_)
            | StepKind::WaitAll(_)
            | StepKind::Run { .. }
            | StepKind::Uses { .. }
            | StepKind::Docker { .. } => {}
        }
        Ok(())
    }
}

impl Trigger {
    pub fn validate(&self) -> Result<(), DeclarationError<'_>> {
        let (event, types) = match self {
            Self::PullRequest(p) => (EventKind::PullRequest, &p.activities),
            Self::PullRequestTarget(p) => (EventKind::PullRequestTarget, &p.activities),
            Self::MergeGroup { activities, .. } => (EventKind::MergeGroup, activities),
            Self::WorkflowRun { activities, .. } => (EventKind::WorkflowRun, activities),
            Self::ImageVersion { activities, .. } => (EventKind::ImageVersion, activities),
            Self::Activity { event, types } => (EventKind::Activity(*event), types),
            Self::Unsupported(fragment) => return Err(DeclarationError::Invalid(fragment)),
            Self::Simple(_)
            | Self::Push(_)
            | Self::Dispatch(_)
            | Self::Schedule(_)
            | Self::Call(_)
            | Self::RepositoryDispatch { .. } => return Ok(()),
        };
        for activity in types {
            if !event.accepts(activity.value) {
                return Err(DeclarationError::WrongActivity { event, activity });
            }
        }
        Ok(())
    }
}

impl EventKind {
    /// Known built-in activity types. Custom repository dispatch names are
    /// free-form and live on the trigger itself.
    pub fn accepts(self, activity: Activity) -> bool {
        use Activity::*;
        match self {
            Self::PullRequest | Self::PullRequestTarget => matches!(
                activity,
                Assigned
                    | Unassigned
                    | Labeled
                    | Unlabeled
                    | Opened
                    | Edited
                    | Closed
                    | Reopened
                    | Synchronize
                    | ConvertedToDraft
                    | Locked
                    | Unlocked
                    | Enqueued
                    | Dequeued
                    | Milestoned
                    | Demilestoned
                    | ReadyForReview
                    | ReviewRequested
                    | ReviewRequestRemoved
                    | AutoMergeEnabled
                    | AutoMergeDisabled
                    | Stacked
            ),
            Self::MergeGroup => activity == ChecksRequested,
            Self::WorkflowRun => matches!(activity, Requested | Completed | InProgress),
            Self::ImageVersion => matches!(activity, Created | Ready | Deleted),
            Self::Activity(event) => match event {
                ActivityEvent::BranchProtectionRule
                | ActivityEvent::DiscussionComment
                | ActivityEvent::IssueComment
                | ActivityEvent::Label
                | ActivityEvent::PullRequestComment
                | ActivityEvent::PullRequestReviewComment => {
                    matches!(activity, Created | Edited | Deleted)
                }
                ActivityEvent::CheckRun => matches!(
                    activity,
                    Completed | Created | Rerequested | RequestedAction
                ),
                ActivityEvent::CheckSuite => activity == Completed,
                ActivityEvent::Discussion => matches!(
                    activity,
                    Created
                        | Edited
                        | Deleted
                        | Transferred
                        | Pinned
                        | Unpinned
                        | Labeled
                        | Unlabeled
                        | Locked
                        | Unlocked
                        | CategoryChanged
                        | Answered
                        | Unanswered
                ),
                ActivityEvent::Issues => matches!(
                    activity,
                    Opened
                        | Edited
                        | Deleted
                        | Transferred
                        | Pinned
                        | Unpinned
                        | Closed
                        | Reopened
                        | Assigned
                        | Unassigned
                        | Labeled
                        | Unlabeled
                        | Locked
                        | Unlocked
                        | Milestoned
                        | Demilestoned
                        | FieldAdded
                        | FieldRemoved
                        | Typed
                        | Untyped
                        | StatusChanged
                ),
                ActivityEvent::Milestone => {
                    matches!(activity, Created | Closed | Opened | Edited | Deleted)
                }
                ActivityEvent::Project => {
                    matches!(activity, Created | Closed | Reopened | Edited | Deleted)
                }
                ActivityEvent::ProjectCard => {
                    matches!(activity, Created | Moved | Converted | Edited | Deleted)
                }
                ActivityEvent::ProjectColumn => {
                    matches!(activity, Created | Updated | Moved | Deleted)
                }
                ActivityEvent::PullRequestReview => {
                    matches!(activity, Submitted | Edited | Dismissed)
                }
                ActivityEvent::RegistryPackage => matches!(activity, Published | Updated),
                ActivityEvent::Release => matches!(
                    activity,
                    Published | Unpublished | Created | Edited | Deleted | Prereleased | Released
                ),
                ActivityEvent::Watch => activity == Started,
            },
            Self::Push
            | Self::Simple(_)
            | Self::RepositoryDispatch
            | Self::Schedule
            | Self::WorkflowDispatch => false,
        }
    }
}

impl Workflow {
    /// Checks declaration shapes in this document. External resolutions,
    /// reachability and runtime expression results remain separate facts.
    pub fn validate(&self) -> Result<(), DeclarationError<'_>> {
        if let Some(fragment) = self.rejected.first() {
            return Err(DeclarationError::Invalid(fragment));
        }
        for trigger in &self.triggers {
            trigger.value.validate()?
        }
        if let Some(c) = &self.concurrency {
            c.value.validate()?
        }
        for job in &self.jobs {
            if let Some(fragment) = job.rejected.first() {
                return Err(DeclarationError::Invalid(fragment));
            }
            if let Some(c) = &job.concurrency {
                c.value.validate()?
            }
            for reference in &job.needs {
                let targets = match &reference.value {
                    Need::Job(id) => std::slice::from_ref(id),
                    Need::Ambiguous(ids) => ids.as_slice(),
                    Need::Missing => continue,
                    Need::Invalid(_) => return Err(DeclarationError::InvalidDependency(reference)),
                };
                if let Some(&target) = targets.iter().find(|&&id| self.job_by_key(id).is_none()) {
                    return Err(DeclarationError::ForeignDependency {
                        job: job.key(),
                        reference,
                        target,
                    });
                }
            }
            if let JobKind::Steps(body) = &job.kind {
                let empty = match &body.runs_on.value {
                    RunsOn::Missing => {
                        return Err(DeclarationError::MissingRunnerSelection(&body.runs_on.span));
                    }
                    RunsOn::Labels(labels) => labels.is_empty(),
                    RunsOn::LabelMapping(Located {
                        value: Setting::Literal(labels),
                        ..
                    })
                    | RunsOn::Group {
                        labels: Some(Setting::Literal(labels)),
                        ..
                    } => labels.is_empty(),
                    RunsOn::Expression(_) | RunsOn::LabelMapping(_) | RunsOn::Group { .. } => false,
                };
                if empty {
                    return Err(DeclarationError::EmptyRunnerSelection(&body.runs_on.span));
                }
                for step in &body.steps {
                    step.validate()?
                }
            }
        }
        Ok(())
    }
}
