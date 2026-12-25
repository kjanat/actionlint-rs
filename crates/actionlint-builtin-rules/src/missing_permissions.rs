use std::cmp::Reverse;
use std::collections::BTreeMap;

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
    PossibleContentsAccess, TokenPermissionsAJobNeeds, TokenUseWithoutAKnownNeed,
    token_permissions_a_job_needs,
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
        let proposal = PermissionProposal::for_every_job(jobs);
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
                    .with_help(proposal.help(jobs)),
                    proposal.fix(context, jobs_key, jobs),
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
        let named = |jobs_per_name: BTreeMap<String, Vec<&Job>>| -> Vec<String> {
            jobs_per_name
                .into_iter()
                .map(|(name, holding)| {
                    if holding.len() == jobs.len() {
                        name
                    } else {
                        format!("{name} in {}", listed_jobs(&holding))
                    }
                })
                .collect()
        };
        let jobs_per_name = |names: fn(&TokenPermissionsAJobNeeds) -> Vec<String>| {
            let mut found: BTreeMap<String, Vec<&Job>> = BTreeMap::new();
            for job in jobs {
                for name in names(&job.needs) {
                    found.entry(name).or_default().push(job.job);
                }
            }
            named(found)
        };
        let add = format!("add {}", listed(additions));
        let open = open_needs(OpenNeedNames {
            uses_without_a_known_need: jobs_per_name(names_of_uses_without_a_known_need),
            possible_pushes: jobs_per_name(names_of_possible_pushes),
            conditions_on_the_repository: jobs_per_name(conditions_on_the_name_of_the_repository),
        });
        match open {
            Some(open) => format!("{add}, plus {open}"),
            None => add,
        }
    }

    fn fix(
        &self,
        context: &RuleContext<'_, WorkflowFile>,
        jobs_key: Span,
        jobs: &[JobWithoutPermissions<'_>],
    ) -> Option<ProposedFix> {
        if !jobs.iter().all(|job| job.needs.are_certain()) {
            return None;
        }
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

fn help_for_one_job(needs: &TokenPermissionsAJobNeeds, place: &str) -> String {
    let open = open_needs(OpenNeedNames {
        uses_without_a_known_need: names_of_uses_without_a_known_need(needs),
        possible_pushes: names_of_possible_pushes(needs),
        conditions_on_the_repository: conditions_on_the_name_of_the_repository(needs),
    });
    match (needs.access().is_empty(), open) {
        (true, None) => {
            format!("the job shows no use of the token, so add permissions: {{}} {place}")
        }
        (true, Some(open)) => format!("add permissions {place} with {open}"),
        (false, None) => format!("add {} {place}", written_on_one_line(needs.access())),
        (false, Some(open)) => format!(
            "add {} {place}, plus {open}",
            written_on_one_line(needs.access())
        ),
    }
}

fn names_of_uses_without_a_known_need(needs: &TokenPermissionsAJobNeeds) -> Vec<String> {
    needs
        .uses_without_a_known_need()
        .iter()
        .map(name_of_token_use)
        .collect()
}

fn names_of_possible_pushes(needs: &TokenPermissionsAJobNeeds) -> Vec<String> {
    needs
        .possible_contents_access()
        .iter()
        .filter_map(|possible| match possible {
            PossibleContentsAccess::WriteWhenItRunsGitPush(pushing) => {
                Some(name_of_token_use(pushing))
            }
            PossibleContentsAccess::ReadWhenThisRepositoryIs(_)
            | PossibleContentsAccess::WriteWhenThisRepositoryIs(_) => None,
        })
        .collect()
}

fn conditions_on_the_name_of_the_repository(needs: &TokenPermissionsAJobNeeds) -> Vec<String> {
    needs
        .possible_contents_access()
        .iter()
        .filter_map(|possible| {
            let (access, repository) = match possible {
                PossibleContentsAccess::ReadWhenThisRepositoryIs(name) => (AccessRank::Read, name),
                PossibleContentsAccess::WriteWhenThisRepositoryIs(name) => {
                    (AccessRank::Write, name)
                }
                PossibleContentsAccess::WriteWhenItRunsGitPush(_) => return None,
            };
            Some(format!(
                "contents: {} if this repository is \"{repository}\"",
                access.name()
            ))
        })
        .collect()
}

/// What a job can need besides the permissions that the file shows.
struct OpenNeedNames {
    uses_without_a_known_need: Vec<String>,
    possible_pushes: Vec<String>,
    conditions_on_the_repository: Vec<String>,
}

fn open_needs(names: OpenNeedNames) -> Option<String> {
    let mut needs = Vec::new();
    if !names.uses_without_a_known_need.is_empty() {
        needs.push(access_of_unknown_uses(names.uses_without_a_known_need));
    }
    if !names.possible_pushes.is_empty() {
        let one_of = if names.possible_pushes.len() == 1 {
            ""
        } else {
            "one of "
        };
        needs.push(format!(
            "contents: write if {one_of}{} runs git push",
            listed_with_a_count_of_the_rest(names.possible_pushes)
        ));
    }
    if !names.conditions_on_the_repository.is_empty() {
        needs.push(listed_with_a_count_of_the_rest(
            names.conditions_on_the_repository,
        ));
    }
    (!needs.is_empty()).then(|| listed(needs))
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

fn name_of_token_use(token_use: &TokenUseWithoutAKnownNeed) -> String {
    match token_use {
        TokenUseWithoutAKnownNeed::Action(name)
        | TokenUseWithoutAKnownNeed::CalledWorkflow(name)
        | TokenUseWithoutAKnownNeed::Command(name) => format!("\"{name}\""),
        TokenUseWithoutAKnownNeed::ScriptInShell(shell) => format!("a \"{shell}\" script"),
        TokenUseWithoutAKnownNeed::ReaderOfAFile(file) => format!("the reader of \"{file}\""),
    }
}

const USES_NAMED_IN_A_HELP_TEXT: usize = 3;

fn access_of_unknown_uses(names: Vec<String>) -> String {
    let verb = if names.len() == 1 { "needs" } else { "need" };
    format!(
        "the access that {} {verb}",
        listed_with_a_count_of_the_rest(names)
    )
}

fn listed_with_a_count_of_the_rest(mut names: Vec<String>) -> String {
    let unnamed = names.len().saturating_sub(USES_NAMED_IN_A_HELP_TEXT);
    names.truncate(USES_NAMED_IN_A_HELP_TEXT);
    if unnamed > 0 {
        names.push(format!("{unnamed} more"));
    }
    listed(names)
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
    if !job.needs.are_certain() {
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
