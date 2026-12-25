use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_rule_analysis::rule_interface::{
    ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::WorkflowFile;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::model::{
    Job, JobKind, PermissionScope, Workflow, permission_scope_name,
};
use actionlint_yaml_syntax::{CollectionStyle, NodePathSegment};

use crate::permission_levels::AccessRank;
use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};
use crate::token_permissions_a_job_needs::{
    PartThatCanNeedMore, TokenPermissionsAJobNeeds, token_permissions_a_job_needs,
};

pub struct MissingPermissions {
    pub requirement: PermissionRequirement,
}

/// The locations follow the `require-at` option of the Go implementation.
///
/// - [`missing_permissions.go`, lines 13 to 22][locations]
///
/// [locations]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/missing_permissions.go#L13-L22
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PermissionRequirement {
    #[default]
    WorkflowOrEveryJob,
    Workflow,
    EveryJob,
    WorkflowAndEveryJob,
}

impl PermissionRequirement {
    pub fn requiring(workflow: bool, every_job: bool) -> Option<Self> {
        match (workflow, every_job) {
            (true, true) => Some(Self::WorkflowAndEveryJob),
            (true, false) => Some(Self::Workflow),
            (false, true) => Some(Self::EveryJob),
            (false, false) => None,
        }
    }

    fn requires_the_workflow(self) -> bool {
        match self {
            Self::Workflow | Self::WorkflowAndEveryJob => true,
            Self::WorkflowOrEveryJob | Self::EveryJob => false,
        }
    }
}

/// A configuration that requires the declaration at a place makes a missing one an error.
pub const JOB_WITHOUT_PERMISSIONS: RuleCode =
    RuleCode::new("job-without-permissions", Severity::Warning);

pub const WORKFLOW_WITHOUT_PERMISSIONS: RuleCode =
    RuleCode::new("workflow-without-permissions", Severity::Error);

impl Rule for MissingPermissions {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "missing-permissions",
        "Report jobs whose token permissions neither the job nor the workflow declares",
        &[&JOB_WITHOUT_PERMISSIONS, &WORKFLOW_WITHOUT_PERMISSIONS],
    );

    /// Without a declaration the token gets the repository's default permissions, as
    /// [the workflow syntax][permissions] says. The severity and the workflows without a finding
    /// follow the CodeQL query `actions/missing-workflow-permissions`. A workflow that only another
    /// workflow calls inherits the permissions of its caller, and the finding stands there.
    ///
    /// - [`MissingActionsPermissions.ql`, lines 29 to 50][codeql-query]
    ///
    /// [permissions]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#permissions
    /// [codeql-query]: https://github.com/github/codeql/blob/6afd16cfdb1dc09ad37c1da20e5490c6b6b08f2b/actions/ql/src/Security/CWE-275/MissingActionsPermissions.ql#L29-L50
    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let workflow = *subject;
        if self.requirement.requires_the_workflow() && workflow.permissions.is_none() {
            report.report(
                &WORKFLOW_WITHOUT_PERMISSIONS,
                workflow.span,
                DiagnosticWording::stating(
                    "the workflow declares no token permissions at its top level, which the configuration requires",
                )
                .with_help(
                    "add permissions at the top level of the workflow, or use permissions: {} to grant none",
                ),
            );
        }
        let jobs_without_permissions = || -> Vec<JobWithoutPermissions<'project>> {
            workflow
                .jobs
                .iter()
                .flat_map(|jobs| &jobs.jobs)
                .filter(|job| job.permissions.is_none())
                .map(|job| JobWithoutPermissions {
                    job,
                    needs: token_permissions_a_job_needs(
                        context.project(),
                        context.scope().document,
                        workflow,
                        job,
                    ),
                })
                .collect()
        };
        match self.requirement {
            PermissionRequirement::Workflow => {}
            PermissionRequirement::EveryJob | PermissionRequirement::WorkflowAndEveryJob => {
                for job in jobs_without_permissions() {
                    report.report_with_severity(
                        &JOB_WITHOUT_PERMISSIONS,
                        job.job.id.span,
                        Severity::Error,
                        DiagnosticWording::stating(format!(
                            "job \"{}\" does not declare token permissions, which the configuration requires on every job",
                            job.job.id.value
                        ))
                        .with_help(help_for_one_job(&job.needs, "to this job")),
                        fix_in_the_job(context, &job),
                    );
                }
            }
            PermissionRequirement::WorkflowOrEveryJob => {
                if workflow.permissions.is_none()
                    && workflow.starts_from_an_event_other_than_workflow_call()
                {
                    report_jobs_with_the_repository_default(
                        workflow,
                        &jobs_without_permissions(),
                        context,
                        report,
                    );
                }
            }
        }
    }
}

struct JobWithoutPermissions<'project> {
    job: &'project Job,
    needs: TokenPermissionsAJobNeeds,
}

fn report_jobs_with_the_repository_default(
    workflow: &Workflow,
    jobs: &[JobWithoutPermissions<'_>],
    context: &RuleContext<'_, WorkflowFile>,
    report: &mut Reporter,
) {
    let declared_jobs = workflow
        .jobs
        .as_ref()
        .map_or(0, |declared| declared.jobs.len());
    let no_job_declares_permissions = jobs.len() == declared_jobs;
    if no_job_declares_permissions
        && jobs.len() > 1
        && let Some(jobs_key) = key_of_the_jobs_mapping(workflow, context)
    {
        let every_list_is_complete = jobs.iter().all(|job| job.needs.are_complete());
        let proposal = PermissionProposal::for_every_job(jobs);
        let (help, fix) = if every_list_is_complete {
            (proposal.help(jobs), proposal.fix(context, jobs_key, jobs))
        } else {
            (help_for_jobs_that_can_need_more(jobs), None)
        };
        report.report_as_one_finding(
            |report| report_each_job_with_the_repository_default(jobs, context, report),
            |report| {
                report_with_fix_when_available(
                    report,
                    &JOB_WITHOUT_PERMISSIONS,
                    jobs_key,
                    DiagnosticWording::stating(
                        "no job declares token permissions, so the token of each job gets the repository default",
                    )
                    .with_help(help),
                    fix,
                );
            },
        );
        return;
    }
    report_each_job_with_the_repository_default(jobs, context, report);
}

fn report_each_job_with_the_repository_default(
    jobs: &[JobWithoutPermissions<'_>],
    context: &RuleContext<'_, WorkflowFile>,
    report: &mut Reporter,
) {
    for job in jobs {
        let consequence = match job.job.kind {
            JobKind::StepRunning(_) => "so the token gets the repository default",
            JobKind::ReusableWorkflowCall(_) => {
                "so the called workflow gets up to the repository default"
            }
        };
        report_with_fix_when_available(
            report,
            &JOB_WITHOUT_PERMISSIONS,
            job.job.id.span,
            DiagnosticWording::stating(format!(
                "job \"{}\" does not declare token permissions, {consequence}",
                job.job.id.value
            ))
            .with_help(help_for_one_job(&job.needs, "to this job or the workflow")),
            fix_in_the_job(context, job),
        );
    }
}

fn key_of_the_jobs_mapping(
    workflow: &Workflow,
    context: &RuleContext<'_, WorkflowFile>,
) -> Option<Span> {
    let jobs = workflow.jobs.as_ref()?;
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    let found = yaml_stream.node_at_span(jobs.span)?;
    match found.path.last()? {
        NodePathSegment::ValueOfEntry { entry, .. } => Some(entry.key.span),
        NodePathSegment::KeyOfEntry { .. } | NodePathSegment::SequenceItem { .. } => None,
    }
}

type AccessPerScope = BTreeMap<PermissionScope, AccessRank>;

static NO_ACCESS: AccessPerScope = BTreeMap::new();

/// The permissions for the top level of a workflow, and those of the jobs that need others.
struct PermissionProposal<'needs> {
    workflow: &'needs AccessPerScope,
    /// The indexes of the jobs that share one set of permissions other than that of the workflow.
    jobs_with_other_permissions: Vec<(&'needs AccessPerScope, Vec<usize>)>,
}

impl<'needs> PermissionProposal<'needs> {
    /// The workflow gets the permissions that every job needs, or the most common set without write
    /// access, and the smaller set of a tie. Every job of a later change gets that default.
    fn for_every_job(jobs: &'needs [JobWithoutPermissions<'_>]) -> Self {
        let mut jobs_per_access = jobs_per_access(jobs);
        let every_job_needs_the_same = jobs_per_access.len() == 1;
        let default_of_the_workflow = jobs_per_access
            .iter()
            .enumerate()
            .filter(|(_, (access, _))| {
                every_job_needs_the_same || access.values().all(|rank| *rank != AccessRank::Write)
            })
            .min_by_key(|(_, (access, sharing))| (Reverse(sharing.len()), access.len()))
            .map(|(index, _)| index);
        let workflow = match default_of_the_workflow {
            Some(index) => jobs_per_access.remove(index).0,
            None => &NO_ACCESS,
        };
        Self {
            workflow,
            jobs_with_other_permissions: jobs_per_access,
        }
    }

    fn help(&self, jobs: &[JobWithoutPermissions<'_>]) -> String {
        let additions: Vec<String> = std::iter::once(format!(
            "{} to the workflow",
            written_on_one_line(self.workflow)
        ))
        .chain(
            self.jobs_with_other_permissions
                .iter()
                .map(|(access, sharing)| {
                    let sharing: Vec<&Job> = sharing.iter().map(|index| jobs[*index].job).collect();
                    format!(
                        "{} to {}",
                        written_on_one_line(access),
                        listed_jobs(&sharing)
                    )
                }),
        )
        .collect();
        format!("add {}", listed(additions))
    }

    fn fix(
        &self,
        context: &RuleContext<'_, WorkflowFile>,
        jobs_key: Span,
        jobs: &[JobWithoutPermissions<'_>],
    ) -> Option<ProposedFix> {
        let mut edits = vec![permissions_before_the_key(
            context,
            jobs_key,
            self.workflow,
        )?];
        for (access, sharing) in &self.jobs_with_other_permissions {
            for index in sharing {
                edits.push(permissions_in_the_job(context, jobs[*index].job, access)?);
            }
        }
        let title = if self.jobs_with_other_permissions.is_empty() {
            format!("Add {}", written_on_one_line(self.workflow))
        } else {
            "Add the permissions that each job needs".to_owned()
        };
        Some(ProposedFix {
            title,
            applicability: FixApplicability::NeedsReview,
            edits,
        })
    }
}

/// The jobs that share one set of permissions, by their indexes.
fn jobs_per_access<'needs>(
    jobs: &'needs [JobWithoutPermissions<'_>],
) -> Vec<(&'needs AccessPerScope, Vec<usize>)> {
    let mut jobs_per_access: Vec<(&AccessPerScope, Vec<usize>)> = Vec::new();
    for (index, job) in jobs.iter().enumerate() {
        let access = job.needs.access();
        match jobs_per_access
            .iter_mut()
            .find(|(known, _)| *known == access)
        {
            Some((_, sharing)) => sharing.push(index),
            None => jobs_per_access.push((access, vec![index])),
        }
    }
    jobs_per_access
}

fn help_for_one_job(needs: &TokenPermissionsAJobNeeds, place: &str) -> String {
    let access = written_on_one_line(needs.access());
    if needs.are_complete() {
        return format!("add {access} {place}");
    }
    let parts = listed_parts("its", needs.parts_that_can_need_more());
    if needs.access().is_empty() {
        format!("add permissions {place} for what {parts} can need")
    } else {
        format!("the job needs at least {access}, and {parts} can need more")
    }
}

fn help_for_jobs_that_can_need_more(jobs: &[JobWithoutPermissions<'_>]) -> String {
    let parts: BTreeSet<PartThatCanNeedMore> = jobs
        .iter()
        .flat_map(|job| job.needs.parts_that_can_need_more())
        .cloned()
        .collect();
    let parts = listed_parts("the", &parts);
    let known_needs: Vec<String> = jobs_per_access(jobs)
        .into_iter()
        .filter(|(access, _)| !access.is_empty())
        .map(|(access, sharing)| {
            let access = written_on_one_line(access);
            if sharing.len() == jobs.len() {
                return format!("each job needs at least {access}");
            }
            let verb = if sharing.len() == 1 { "needs" } else { "need" };
            let sharing: Vec<&Job> = sharing.iter().map(|index| jobs[*index].job).collect();
            format!("{} {verb} at least {access}", listed_jobs(&sharing))
        })
        .collect();
    if known_needs.is_empty() {
        format!("add permissions to each job or the workflow for what {parts} can need")
    } else {
        format!("{}, and {parts} can need more", known_needs.join(", "))
    }
}

const ACTIONS_NAMED_IN_A_HELP_TEXT: usize = 3;

fn listed_parts(owner: &str, parts: &BTreeSet<PartThatCanNeedMore>) -> String {
    let mut listed_parts = Vec::new();
    let mut names = Vec::new();
    for part in parts {
        match part {
            PartThatCanNeedMore::Scripts => listed_parts.push(format!("{owner} scripts")),
            PartThatCanNeedMore::Containers => listed_parts.push(format!("{owner} containers")),
            PartThatCanNeedMore::ActionOrCalledWorkflow(name) => {
                names.push(format!("\"{name}\""));
            }
        }
    }
    let unnamed = names.len().saturating_sub(ACTIONS_NAMED_IN_A_HELP_TEXT);
    names.truncate(ACTIONS_NAMED_IN_A_HELP_TEXT);
    listed_parts.extend(names);
    match unnamed {
        0 => {}
        1 => listed_parts.push("1 other".to_owned()),
        _ => listed_parts.push(format!("{unnamed} others")),
    }
    listed(listed_parts)
}

fn listed(mut items: Vec<String>) -> String {
    match (items.pop(), items.is_empty()) {
        (None, _) => String::new(),
        (Some(only), true) => only,
        (Some(last), false) => format!("{} and {last}", items.join(", ")),
    }
}

fn listed_jobs(jobs: &[&Job]) -> String {
    let noun = if jobs.len() == 1 { "job" } else { "jobs" };
    let names = jobs.iter().map(|job| format!("\"{}\"", job.id.value));
    format!("{noun} {}", listed(names.collect()))
}

fn written_on_one_line(access: &AccessPerScope) -> String {
    let entries: Vec<String> = access
        .iter()
        .map(|(scope, rank)| format!("{}: {}", permission_scope_name(*scope), rank.name()))
        .collect();
    format!("permissions: {{{}}}", entries.join(", "))
}

fn fix_in_the_job(
    context: &RuleContext<'_, WorkflowFile>,
    job: &JobWithoutPermissions<'_>,
) -> Option<ProposedFix> {
    if !job.needs.are_complete() {
        return None;
    }
    Some(ProposedFix {
        title: format!("Add {}", written_on_one_line(job.needs.access())),
        applicability: FixApplicability::NeedsReview,
        edits: vec![permissions_in_the_job(
            context,
            job.job,
            job.needs.access(),
        )?],
    })
}

fn permissions_in_the_job(
    context: &RuleContext<'_, WorkflowFile>,
    job: &Job,
    access: &AccessPerScope,
) -> Option<ProposedEdit> {
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    let mapping = yaml_stream.node_at_span(job.span)?.node.as_mapping()?;
    if mapping.style != CollectionStyle::Block {
        return None;
    }
    permissions_before_the_key(context, mapping.entries.first()?.key.span, access)
}

/// The comment lines directly above a key belong to it, so the permissions stand above them.
fn without_the_comment_lines_at_the_end<'text>(lines: &'text str, indentation: &str) -> &'text str {
    let mut remaining = lines;
    while let Some(earlier) = remaining.strip_suffix('\n') {
        let start_of_the_last_line = earlier.rfind('\n').map_or(0, |line_break| line_break + 1);
        let is_a_comment_of_the_key = earlier[start_of_the_last_line..]
            .strip_prefix(indentation)
            .is_some_and(|text| text.starts_with('#'));
        if !is_a_comment_of_the_key {
            break;
        }
        remaining = &remaining[..start_of_the_last_line];
    }
    remaining
}

/// The key has to be the first text of its line, behind spaces only.
fn permissions_before_the_key(
    context: &RuleContext<'_, WorkflowFile>,
    key: Span,
    access: &AccessPerScope,
) -> Option<ProposedEdit> {
    editable_source_text(context, key)?;
    let before_the_key = context
        .scope()
        .document
        .source()
        .slice(Span::new(ByteOffset::new(0), key.start())?)?;
    let indentation = before_the_key
        .rsplit_once('\n')
        .map_or(before_the_key, |(_, line)| line);
    if !indentation.bytes().all(|byte| byte == b' ') {
        return None;
    }
    let earlier_lines = without_the_comment_lines_at_the_end(
        &before_the_key[..before_the_key.len() - indentation.len()],
        indentation,
    );
    let place = ByteOffset::from_usize(earlier_lines.len() + indentation.len())?;
    let line_end = if earlier_lines.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines = Vec::new();
    if access.is_empty() {
        lines.push("permissions: {}".to_owned());
    } else {
        lines.push("permissions:".to_owned());
        lines.extend(
            access.iter().map(|(scope, rank)| {
                format!("  {}: {}", permission_scope_name(*scope), rank.name())
            }),
        );
    }
    let mut replacement = lines.join(&format!("{line_end}{indentation}"));
    replacement.push_str(line_end);
    let follows_a_blank_line = earlier_lines
        .strip_suffix(line_end)
        .is_some_and(|text| text.ends_with('\n'));
    if follows_a_blank_line {
        replacement.push_str(line_end);
    }
    replacement.push_str(indentation);
    Some(ProposedEdit {
        span: Span::empty_at(place),
        replacement,
    })
}
