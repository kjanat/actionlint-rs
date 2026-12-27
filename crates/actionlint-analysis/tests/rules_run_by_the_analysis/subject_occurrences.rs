use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::Job;
use actionlint_rule_analysis::subjects::Step;
use indoc::indoc;

use crate::common::OBSERVED;
use crate::common::add_action_manifest;
use crate::common::add_workflow;
use crate::common::observed;
use crate::common::observed_findings;

struct ReportsEveryJobAtItsId;

impl Rule for ReportsEveryJobAtItsId {
    type Subject = Job;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-every-job", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Job,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        report.report(&OBSERVED, subject.id.span, "job");
    }
}

struct ReportsEveryStep;

impl Rule for ReportsEveryStep {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-every-step", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        _context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        report.report(&OBSERVED, subject.span, "step");
    }
}

fn two_workflows_and_a_composite_action() -> actionlint_project_model::Project {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "build.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo build one
                  - parallel:
                      - run: echo build two
                      - run: echo build three
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo test one
                  - uses: actions/checkout@v4
        "#},
    );
    add_workflow(
        &mut builder,
        "release.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/build.yml
              publish:
                runs-on: ubuntu-latest
                steps:
                  - run: echo publish
        "#},
    );
    add_action_manifest(
        &mut builder,
        "local/action.yml",
        indoc! {r#"
            name: Local
            description: Two composite steps
            runs:
              using: composite
              steps:
                - uses: actions/checkout@v4
                - uses: actions/cache@v4
        "#},
    );
    builder.build()
}

#[test]
fn a_job_rule_runs_on_every_job_of_every_workflow_and_on_nothing_else() {
    let project = two_workflows_and_a_composite_action();
    let rules = RuleSet::new().with_rule(ReportsEveryJobAtItsId).unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-every-job", "build.yml", "build", "job"),
            observed("reports-every-job", "build.yml", "test", "job"),
            observed("reports-every-job", "release.yml", "call", "job"),
            observed("reports-every-job", "release.yml", "publish", "job"),
        ]
    );
}

#[test]
fn a_step_rule_runs_on_every_step_of_every_job_and_composite_action_and_on_nothing_else() {
    let project = two_workflows_and_a_composite_action();
    let rules = RuleSet::new().with_rule(ReportsEveryStep).unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-every-step", "build.yml", "run: echo build one", "step"),
            observed("reports-every-step", "build.yml", "run: echo build two", "step"),
            observed("reports-every-step", "build.yml", "run: echo build three", "step"),
            observed("reports-every-step", "build.yml", "run: echo test one", "step"),
            observed("reports-every-step", "build.yml", "uses: actions/checkout@v4", "step"),
            observed("reports-every-step", "release.yml", "run: echo publish", "step"),
            observed("reports-every-step", "local/action.yml", "uses: actions/checkout@v4", "step"),
            observed("reports-every-step", "local/action.yml", "uses: actions/cache@v4", "step"),
        ]
    );
}
