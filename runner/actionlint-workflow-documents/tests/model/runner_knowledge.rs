use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model_queries::RunnerHosting;
use actionlint_workflow_documents::model_queries::RunnerKnowledge;
use actionlint_workflow_documents::model_queries::RunnerPlatform;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow_documents::model_queries::runner_knowledge_of_job;
use indoc::formatdoc;
use indoc::indoc;

use crate::lowered_workflow;

fn single_job_workflow(runs_on: &str) -> Workflow {
    lowered_workflow(&formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: {runs_on}
                steps:
                  - run: echo
        "#
    ))
}

#[test]
fn runner_knowledge_of_jobs_without_runner_labels() {
    let workflow = lowered_workflow(indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/reusable.yml
              without-runs-on:
                steps:
                  - run: echo
              expression:
                runs-on: ${{ inputs.runner }}
              group-expression:
                runs-on:
                  group: g
                  labels: ${{ inputs.labels }}
              hosted-in-group:
                runs-on:
                  group: g
                  labels: [ubuntu-latest]
        "#});
    let knowledge: Vec<RunnerKnowledge> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(runner_knowledge_of_job)
        .collect();
    similar_asserts::assert_eq!(
        actual: knowledge,
        expected: [
            RunnerKnowledge::undetermined(UndeterminedRunnerPlatform::JobCallsAReusableWorkflow),
            RunnerKnowledge::undetermined(UndeterminedRunnerPlatform::JobWithoutRunsOn),
            RunnerKnowledge::undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression),
            RunnerKnowledge::undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression),
            RunnerKnowledge {
                platform: RunnerPlatform::MacOsOrLinux,
                hosting: RunnerHosting::SelfHostedOrUndetermined,
            },
        ]
    );
}

#[test]
fn runner_labels_decide_the_platform_and_conflicting_labels_leave_it_undetermined() {
    let cases: [(&str, RunnerPlatform); 13] = [
        ("xcode-27", RunnerPlatform::MacOsOrLinux),
        ("Xcode-27", RunnerPlatform::MacOsOrLinux),
        ("[self-hosted, linux]", RunnerPlatform::MacOsOrLinux),
        ("[self-hosted, macos, x64]", RunnerPlatform::MacOsOrLinux),
        ("windows-latest", RunnerPlatform::Windows),
        ("buildkite-windows", RunnerPlatform::Windows),
        (
            "[ubuntu-latest, windows]",
            RunnerPlatform::Undetermined(
                UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms,
            ),
        ),
        ("[linux, ubuntu-latest]", RunnerPlatform::MacOsOrLinux),
        (
            "${{ matrix.os }}",
            RunnerPlatform::Undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression),
        ),
        (
            "[self-hosted, '${{ matrix.os }}']",
            RunnerPlatform::Undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression),
        ),
        (
            "self-hosted",
            RunnerPlatform::Undetermined(
                UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform,
            ),
        ),
        (
            "{group: linux-runners, labels: [linux]}",
            RunnerPlatform::MacOsOrLinux,
        ),
        (
            "{group: runners}",
            RunnerPlatform::Undetermined(
                UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform,
            ),
        ),
    ];
    let platform = |runs_on: &str| {
        let workflow = single_job_workflow(runs_on);
        runner_knowledge_of_job(&workflow.jobs.as_ref().unwrap().jobs[0]).platform
    };
    let actual: Vec<(&str, RunnerPlatform)> = cases
        .iter()
        .map(|(runs_on, _)| (*runs_on, platform(runs_on)))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: cases.to_vec());
}
