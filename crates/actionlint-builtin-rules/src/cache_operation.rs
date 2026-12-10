use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, JobCacheMode, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence, StepCacheMode, UsesStep, UsesStepView,
};
use actionlint_semantic_facts::CacheModeGrant;
use actionlint_workflow_model::CacheMode;

use crate::github_probe_runs;

pub struct CacheOperation;

/// A cache action that the cache-mode forbids logs a warning, and its step succeeds.
///
/// - `actions/cache/save` under `cache-mode: read`: the workflow ran, and GitHub said
///   "Cache reservation failed: cache write denied: token has no writable scopes"
///   ([probe file][save-under-read], [run][save-under-read-run])
/// - `actions/cache/restore` under `cache-mode: write-only`: the workflow ran, and GitHub said
///   "cache read denied: token has no readable scopes"
///   ([probe file][restore-under-write-only], [run][restore-under-write-only-run])
/// - `actions/cache` under `cache-mode: none`: the workflow ran
///   ([probe file][under-none], [run][under-none-run])
/// - a called job without cache-mode that saves, under the caller's `cache-mode: read`: the
///   workflow ran, and GitHub said "cache write denied: token has no writable scopes"
///   ([probe file][caller-read], [run][caller-read-run])
/// - `actions/cache/save` without cache-mode: the workflow ran
///   ([probe file][control], [run][control-run])
///
/// [save-under-read]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-cache-save-under-read-cache-mode.yml
/// [save-under-read-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279161
/// [restore-under-write-only]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-cache-restore-under-write-only-cache-mode.yml
/// [restore-under-write-only-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279487
/// [under-none]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-cache-under-none-cache-mode.yml
/// [under-none-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279226
/// [caller-read]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-caller-read-cache-mode-calls-a-saving-workflow.yml
/// [caller-read-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279522
/// [control]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-cache-save-without-cache-mode.yml
/// [control-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279506
pub const CACHE_OPERATION_BLOCKED_BY_CACHE_MODE: RuleCode = RuleCode {
    name: "cache-operation-blocked-by-cache-mode",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::CACHE_SAVE_UNDER_READ_CACHE_MODE_PROBE,
                github_probe_runs::CACHE_RESTORE_UNDER_WRITE_ONLY_CACHE_MODE_PROBE,
                github_probe_runs::CACHE_UNDER_NONE_CACHE_MODE_PROBE,
                github_probe_runs::CALLER_READ_CACHE_MODE_CALLS_A_SAVING_WORKFLOW_PROBE,
            ],
        },
    ),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CacheAccess {
    pub(crate) reads: bool,
    pub(crate) writes: bool,
}

pub(crate) fn cache_access(mode: CacheMode) -> CacheAccess {
    match mode {
        CacheMode::NoAccess => CacheAccess {
            reads: false,
            writes: false,
        },
        CacheMode::Read => CacheAccess {
            reads: true,
            writes: false,
        },
        CacheMode::WriteOnly => CacheAccess {
            reads: false,
            writes: true,
        },
        CacheMode::ReadAndWrite => CacheAccess {
            reads: true,
            writes: true,
        },
    }
}

pub(crate) fn cache_mode_spelling(mode: CacheMode) -> &'static str {
    match mode {
        CacheMode::NoAccess => "none",
        CacheMode::Read => "read",
        CacheMode::WriteOnly => "write-only",
        CacheMode::ReadAndWrite => "write",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheActionOperation {
    RestoreAndSave,
    Restore,
    Save,
}

struct CacheAction<'uses> {
    name: &'uses str,
    operation: CacheActionOperation,
}

/// The cache actions follow `CacheAction` of the Go implementation.
///
/// - [`uses.go`, line 94][go-cache-action]
///
/// [go-cache-action]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/calls/callreferences/uses.go#L94
fn cache_action(uses: &str) -> Option<CacheAction<'_>> {
    let (name, git_ref) = uses.split_once('@')?;
    if git_ref.is_empty() || uses.contains("${{") {
        return None;
    }
    let (owner, rest) = name.split_once('/')?;
    let (repository, path) = match rest.split_once('/') {
        Some((repository, path)) => (repository, Some(path)),
        None => (rest, None),
    };
    if !owner.eq_ignore_ascii_case("actions") || !repository.eq_ignore_ascii_case("cache") {
        return None;
    }
    let operation = match path {
        None => CacheActionOperation::RestoreAndSave,
        Some("restore") => CacheActionOperation::Restore,
        Some("save") => CacheActionOperation::Save,
        Some(_) => return None,
    };
    Some(CacheAction { name, operation })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockedCacheOperation {
    Restore,
    Save,
    RestoreAndSave,
}

impl BlockedCacheOperation {
    fn description(self) -> &'static str {
        match self {
            Self::Restore => "restore caches",
            Self::Save => "save caches",
            Self::RestoreAndSave => "restore or save caches",
        }
    }

    fn github_warning(self) -> &'static str {
        match self {
            Self::Restore => "GitHub logs \"cache read denied: token has no readable scopes\"",
            Self::Save => "GitHub logs \"cache write denied: token has no writable scopes\"",
            Self::RestoreAndSave => {
                "GitHub logs \"cache read denied\" when it restores and \"cache write denied\" when it saves"
            }
        }
    }
}

fn blocked_operation(
    operation: CacheActionOperation,
    mode: CacheMode,
) -> Option<BlockedCacheOperation> {
    let access = cache_access(mode);
    match operation {
        CacheActionOperation::RestoreAndSave if !access.reads && !access.writes => {
            Some(BlockedCacheOperation::RestoreAndSave)
        }
        CacheActionOperation::Restore if !access.reads => Some(BlockedCacheOperation::Restore),
        CacheActionOperation::Save if !access.writes => Some(BlockedCacheOperation::Save),
        CacheActionOperation::RestoreAndSave
        | CacheActionOperation::Restore
        | CacheActionOperation::Save => None,
    }
}

impl Rule for CacheOperation {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "cache-operation",
        description: "Report a cache action whose restore or save the cache-mode of its job blocks",
        codes: &[&CACHE_OPERATION_BLOCKED_BY_CACHE_MODE],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let Some(action) = cache_action(&subject.uses.text.value) else {
            return;
        };
        let span = subject.uses.text.span;
        let wording = |operation: BlockedCacheOperation, mode: CacheMode, declared_by: &str| {
            DiagnosticWording::stating(format!(
                "\"{}\" cannot {} under cache-mode \"{}\" of {declared_by}, and the step succeeds without it",
                action.name,
                operation.description(),
                cache_mode_spelling(mode)
            ))
            .with_help(format!(
                "{}. Remove the step, or choose a cache action and a cache-mode that allow the operation",
                operation.github_warning()
            ))
        };
        let declared = match &context.inherited().cache_mode {
            StepCacheMode::StepOfAJob(JobCacheMode::DeclaredByTheJob(mode)) => (mode, "its job"),
            StepCacheMode::StepOfAJob(JobCacheMode::DeclaredByTheWorkflow(mode)) => {
                (mode, "its workflow")
            }
            StepCacheMode::StepOfAJob(JobCacheMode::InheritedFromCallers(callers)) => {
                for caller in callers {
                    let CacheModeGrant::Declared(mode) = caller.grant else {
                        continue;
                    };
                    if let Some(operation) = blocked_operation(action.operation, mode.value) {
                        report.report_through_calls(
                            &CACHE_OPERATION_BLOCKED_BY_CACHE_MODE,
                            span,
                            &caller.called_through,
                            wording(operation, mode.value, "the calling job"),
                        );
                    }
                }
                return;
            }
            StepCacheMode::CompositeActionStep => return,
        };
        let (mode, declared_by) = declared;
        if let Some(operation) = blocked_operation(action.operation, mode.value) {
            report.report(
                &CACHE_OPERATION_BLOCKED_BY_CACHE_MODE,
                span,
                wording(operation, mode.value, declared_by),
            );
        }
    }
}
