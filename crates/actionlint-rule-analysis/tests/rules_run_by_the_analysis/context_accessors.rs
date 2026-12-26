use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::StepPosition;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::Job;
use actionlint_rule_analysis::subjects::ReusableWorkflowCall;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallView;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallee;
use actionlint_rule_analysis::subjects::Step;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::steps_in_sequence;
use indoc::indoc;

use crate::common::OBSERVED;
use crate::common::add_action_manifest;
use crate::common::add_workflow;
use crate::common::observed;
use crate::common::observed_findings;

struct ReportsTheOwnerOfEveryStep;

impl Rule for ReportsTheOwnerOfEveryStep {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-the-step-owner", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let owner = match context.scope().owner {
            ScopeOwner::Steps(StepSequenceOwner::Job { job, .. }) => {
                format!("job {}", job.id.value)
            }
            ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. }) => {
                "composite action".to_owned()
            }
            ScopeOwner::DocumentFile
            | ScopeOwner::Workflow { .. }
            | ScopeOwner::Job { .. }
            | ScopeOwner::ActionManifest { .. } => "another owner".to_owned(),
        };
        report.report(
            &OBSERVED,
            subject.span,
            format!("{owner} in {}", context.scope().document.source().name()),
        );
    }
}

#[test]
fn a_step_rule_reads_the_enclosing_job_or_composite_action_from_scope() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo build
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo test
        "#},
    );
    add_action_manifest(
        &mut builder,
        "local/action.yml",
        indoc! {r#"
            name: Local
            description: One composite step
            runs:
              using: composite
              steps:
                - uses: actions/checkout@v4
        "#},
    );
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsTheOwnerOfEveryStep)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-the-step-owner", "ci.yml", "run: echo build", "job build in ci.yml"),
            observed("reports-the-step-owner", "ci.yml", "run: echo test", "job test in ci.yml"),
            observed(
                "reports-the-step-owner",
                "local/action.yml",
                "uses: actions/checkout@v4",
                "composite action in local/action.yml"
            ),
        ]
    );
}

struct ReportsTheInheritedEnvironmentNames;

impl Rule for ReportsTheInheritedEnvironmentNames {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-inherited-environment", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let names: Vec<&str> = context
            .inherited()
            .environment
            .blocks()
            .iter()
            .flat_map(|block| match block.variables() {
                Templated::Literal(mapping) => mapping.value.entries.as_slice(),
                Templated::SingleExpression(_) | Templated::Interpolated(_) => &[],
            })
            .filter_map(|entry| match entry {
                TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
            .collect();
        report.report(&OBSERVED, subject.span, names.join(" "));
    }
}

#[test]
fn a_step_rule_reads_the_workflow_and_job_environment_through_inherited() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            env:
              WORKFLOW_LEVEL: workflow
            jobs:
              with-job-env:
                runs-on: ubuntu-latest
                env:
                  JOB_LEVEL: job
                steps:
                  - run: echo with job env
              without-job-env:
                runs-on: ubuntu-latest
                steps:
                  - run: echo without job env
        "#},
    );
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsTheInheritedEnvironmentNames)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed(
                "reports-inherited-environment",
                "ci.yml",
                "run: echo with job env",
                "WORKFLOW_LEVEL JOB_LEVEL"
            ),
            observed(
                "reports-inherited-environment",
                "ci.yml",
                "run: echo without job env",
                "WORKFLOW_LEVEL"
            ),
        ]
    );
}

struct ReportsThePrecedingStepIds;

impl Rule for ReportsThePrecedingStepIds {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-preceding-steps", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let Some(id) = &subject.id else {
            return;
        };
        let (relation, earlier) = match context.preceding().position {
            StepPosition::Sequential { earlier } => ("after", earlier),
            StepPosition::InsideParallelGroup { earlier_than_group } => {
                ("in a group after", earlier_than_group)
            }
        };
        let earlier_ids: Vec<&str> = steps_in_sequence(earlier)
            .into_iter()
            .filter_map(|step| step.id.as_ref().map(|id| id.value.as_str()))
            .collect();
        report.report(
            &OBSERVED,
            id.span,
            format!("{relation} [{}]", earlier_ids.join(", ")),
        );
    }
}

#[test]
fn a_step_rule_reads_only_the_earlier_steps_of_its_sequence_through_preceding() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - id: first
                    run: echo first
                  - id: second
                    run: echo second
                  - parallel:
                      - id: grouped
                        run: echo grouped
                  - id: last
                    run: echo last
              other:
                runs-on: ubuntu-latest
                steps:
                  - id: alone
                    run: echo alone
        "#},
    );
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsThePrecedingStepIds)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-preceding-steps", "ci.yml", "first", "after []"),
            observed("reports-preceding-steps", "ci.yml", "second", "after [first]"),
            observed(
                "reports-preceding-steps",
                "ci.yml",
                "grouped",
                "in a group after [first, second]"
            ),
            observed(
                "reports-preceding-steps",
                "ci.yml",
                "last",
                "after [first, second, grouped]"
            ),
            observed("reports-preceding-steps", "ci.yml", "alone", "after []"),
        ]
    );
}

struct ReportsTheCalleeDocument;

impl Rule for ReportsTheCalleeDocument {
    type Subject = UsesStep;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-the-callee", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let callee = match context.callee() {
            Resolution::Resolved(action) => match &action.declaration {
                ActionDeclaration::ManifestFile { manifest } => context
                    .project()
                    .document(*manifest)
                    .map_or("a missing document", |document| document.source().name())
                    .to_owned(),
                ActionDeclaration::DockerfileWithoutManifest { .. }
                | ActionDeclaration::ContainerImageInUses { .. } => {
                    "an action without a manifest".to_owned()
                }
            },
            Resolution::DependsOnCallerCheckout => "depends on the caller checkout".to_owned(),
            Resolution::Unavailable(_) => "unavailable".to_owned(),
            Resolution::Unresolved => "unresolved".to_owned(),
        };
        report.report(&OBSERVED, subject.uses.text.span, callee);
    }
}

#[test]
fn a_uses_step_rule_reads_the_resolved_manifest_through_callee() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./local
                  - uses: actions/checkout@v4
        "#},
    );
    let manifest = add_action_manifest(
        &mut builder,
        "local/action.yml",
        indoc! {r#"
            name: Local
            description: One composite step
            runs:
              using: composite
              steps:
                - uses: actions/cache@v4
        "#},
    );
    let action = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: "local".to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    let local_calls: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.specification.text.value == "./local")
        .map(|site| site.id)
        .collect();
    for call in local_calls {
        builder
            .resolve_uses(call, UsesResolution::Action(action))
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsTheCalleeDocument).unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-the-callee", "ci.yml", "./local", "local/action.yml"),
            observed("reports-the-callee", "ci.yml", "actions/checkout@v4", "unresolved"),
            observed(
                "reports-the-callee",
                "local/action.yml",
                "actions/cache@v4",
                "unresolved"
            ),
        ]
    );
}

const REJECTED_AT_LOAD: RuleCode = RuleCode::new("rejected-at-load", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

struct RejectsEveryJobAtLoad;

impl Rule for RejectsEveryJobAtLoad {
    type Subject = Job;

    const METADATA: RuleMetadata =
        RuleMetadata::new("rejects-every-job", "test rule", &[&REJECTED_AT_LOAD]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Job,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        report.report(&REJECTED_AT_LOAD, subject.id.span, "job rejected at load");
    }
}

fn first_load_rejection_in_the_callee(context: &RuleContext<'_, ReusableWorkflowCall>) -> String {
    let ReusableWorkflowCallee::Callable { document, .. } = context.callee() else {
        return "no callable callee".to_owned();
    };
    context
        .first_load_rejection_that_another_rule_reports_in(document)
        .map_or("none".to_owned(), |rejection| {
            document
                .source()
                .slice(rejection.location.span)
                .unwrap_or_default()
                .to_owned()
        })
}

struct ReadsLoadRejectionsOfTheCallee;

impl Rule for ReadsLoadRejectionsOfTheCallee {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reads-load-rejections", "test rule", &[&OBSERVED])
            .reading_the_load_rejections_that_other_rules_report();

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        report.report(
            &OBSERVED,
            subject.uses.text.span,
            first_load_rejection_in_the_callee(context),
        );
    }
}

struct ReadsNoLoadRejections;

impl Rule for ReadsNoLoadRejections {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reads-no-load-rejections", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        report.report(
            &OBSERVED,
            subject.uses.text.span,
            first_load_rejection_in_the_callee(context),
        );
    }
}

#[test]
fn a_call_rule_that_reads_load_rejections_runs_after_the_other_rules_and_sees_the_first_one() {
    let mut builder = ProjectBuilder::new();
    let caller = add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/called.yml
        "#},
    );
    let called = add_workflow(
        &mut builder,
        "called.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              first:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              second:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let calls: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.id.document == caller)
        .map(|site| site.id)
        .collect();
    for call in calls {
        builder
            .resolve_uses(call, UsesResolution::ReusableWorkflow(called))
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReadsLoadRejectionsOfTheCallee)
        .unwrap()
        .with_rule(ReadsNoLoadRejections)
        .unwrap()
        .with_rule(RejectsEveryJobAtLoad)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report)
            .into_iter()
            .filter(|finding| finding.rule != "rejects-every-job")
            .collect::<Vec<_>>(),
        expected: [
            observed(
                "reads-load-rejections",
                "ci.yml",
                "./.github/workflows/called.yml",
                "first"
            ),
            observed(
                "reads-no-load-rejections",
                "ci.yml",
                "./.github/workflows/called.yml",
                "none"
            ),
        ]
    );
}
