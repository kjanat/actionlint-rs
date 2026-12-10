use actionlint_analysis_engine::analyze;
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, ProjectBuilder, UsesResolution, UsesSiteId,
    steps_in_sequence,
};
use actionlint_rule_api::{
    Reporter, Resolution, Rule, RuleContext, RuleMetadata, RuleSet, ScopeOwner, Step, UsesStep,
    UsesStepView,
};
use actionlint_semantic_facts::StepPosition;
use actionlint_workflow_model::{StepSequenceOwner, Templated, TemplatedMappingEntry};
use indoc::indoc;

use crate::common::{OBSERVED, add_action_manifest, add_workflow, observed, observed_findings};

struct ReportsTheOwnerOfEveryStep;

impl Rule for ReportsTheOwnerOfEveryStep {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-the-step-owner",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_model::Step,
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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-inherited-environment",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_model::Step,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let names: Vec<&str> = context
            .inherited()
            .environment
            .blocks()
            .iter()
            .flat_map(|block| match block {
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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-preceding-steps",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_model::Step,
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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-the-callee",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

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
