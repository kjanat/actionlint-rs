use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model_queries::RunnerHosting;
use actionlint_workflow_documents::model_queries::RunnerLabelsOfCombination;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;
use actionlint_workflow_documents::model_queries::github_hosted_runner_architecture;
use actionlint_workflow_documents::model_queries::scheduled_runners_of_job;
use indoc::indoc;

use crate::lowered_workflow;

type RunnerOfCombination = (RunnerOperatingSystem, RunnerHosting, Vec<(String, String)>);

fn scheduled_runners(text: &str) -> Option<Vec<RunnerOfCombination>> {
    let workflow = lowered_workflow(text);
    let job = &workflow.jobs.as_ref().unwrap().jobs[0];
    scheduled_runners_of_job(job).map(|runners| {
        runners
            .iter()
            .map(|runner| {
                (
                    runner.operating_system(),
                    runner.hosting(),
                    runner
                        .matrix_combination
                        .iter()
                        .map(|(name, value)| (name.clone(), text_of(value)))
                        .collect(),
                )
            })
            .collect()
    })
}

fn text_of(value: &RawValue) -> String {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => text.clone(),
        RawValueKind::Sequence(items) => format!(
            "[{}]",
            items.iter().map(text_of).collect::<Vec<_>>().join(", ")
        ),
        other @ (RawValueKind::Scalar(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Mapping(_)
        | RawValueKind::Unavailable) => {
            panic!("a matrix value of this test is a string or a list: {other:?}")
        }
    }
}

fn combination(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn a_matrix_value_in_runs_on_gives_each_combination_its_runner() {
    similar_asserts::assert_eq!(
        actual: scheduled_runners(indoc! {r#"
            on: push
            jobs:
              test:
                strategy:
                  matrix:
                    os: [macos-15, ubuntu-latest, [self-hosted, macos]]
                runs-on: ${{ matrix.os }}
                steps:
                  - run: echo
        "#}),
        expected: Some(vec![
            (
                RunnerOperatingSystem::MacOs,
                RunnerHosting::GitHubHosted,
                combination(&[("os", "macos-15")])
            ),
            (
                RunnerOperatingSystem::Linux,
                RunnerHosting::GitHubHosted,
                combination(&[("os", "ubuntu-latest")])
            ),
            (
                RunnerOperatingSystem::MacOs,
                RunnerHosting::SelfHostedOrUndetermined,
                combination(&[("os", "[self-hosted, macos]")])
            ),
        ])
    );
}

#[test]
fn a_job_without_a_matrix_runs_once_on_its_labels() {
    similar_asserts::assert_eq!(
        actual: scheduled_runners(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: [macos-26]
                steps:
                  - run: echo
        "#}),
        expected: Some(vec![(
            RunnerOperatingSystem::MacOs,
            RunnerHosting::GitHubHosted,
            Vec::new()
        )])
    );
    similar_asserts::assert_eq!(
        actual: scheduled_runners(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: { group: macs, labels: [macos-26] }
                steps:
                  - run: echo
        "#}),
        expected: Some(vec![(
            RunnerOperatingSystem::MacOs,
            RunnerHosting::SelfHostedOrUndetermined,
            Vec::new()
        )])
    );
}

#[test]
fn a_hosted_label_names_the_architecture_of_its_runner_image() {
    similar_asserts::assert_eq!(
        actual: ["ubuntu-latest", "Ubuntu-24.04-ARM", "macos-15", "macos-15-intel", "linux"]
            .map(github_hosted_runner_architecture),
        expected: [Some("x64"), Some("arm64"), Some("arm64"), Some("x64"), None]
    );
}

#[test]
fn a_runner_group_names_its_group_from_the_literal_or_the_matrix_value() {
    let workflow = lowered_workflow(indoc! {r#"
        on: push
        jobs:
          literal:
            runs-on: { group: large, labels: [linux] }
            steps:
              - run: echo
          matrix:
            strategy:
              matrix:
                group: [small, 1]
            runs-on: { group: '${{ matrix.group }}', labels: linux }
            steps:
              - run: echo
    "#});
    let labels: Vec<Vec<RunnerLabelsOfCombination>> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(|job| {
            scheduled_runners_of_job(job)
                .unwrap()
                .into_iter()
                .map(|runner| runner.labels)
                .collect()
        })
        .collect();
    let in_group = |group: &str| RunnerLabelsOfCombination::Known {
        labels: vec!["linux".to_owned()],
        runner_group: Some(group.to_owned()),
    };
    similar_asserts::assert_eq!(
        actual: labels,
        expected: [
            vec![in_group("large")],
            vec![in_group("small"), RunnerLabelsOfCombination::Undetermined],
        ]
    );
}

#[test]
fn runs_on_from_another_expression_leaves_each_runner_undetermined() {
    similar_asserts::assert_eq!(
        actual: scheduled_runners(indoc! {r#"
            on: push
            jobs:
              test:
                strategy:
                  matrix:
                    go: ['1.25', '1.26']
                runs-on: ${{ vars.RUNNER }}
                steps:
                  - run: echo
        "#}),
        expected: Some(vec![
            (
                RunnerOperatingSystem::Undetermined,
                RunnerHosting::SelfHostedOrUndetermined,
                combination(&[("go", "1.25")])
            ),
            (
                RunnerOperatingSystem::Undetermined,
                RunnerHosting::SelfHostedOrUndetermined,
                combination(&[("go", "1.26")])
            ),
        ])
    );
}

#[test]
fn a_matrix_from_an_expression_or_a_reusable_workflow_call_has_no_scheduled_runners() {
    for text in [
        indoc! {r#"
            on: push
            jobs:
              test:
                strategy:
                  matrix: ${{ fromJSON(vars.MATRIX) }}
                runs-on: ${{ matrix.os }}
                steps:
                  - run: echo
        "#},
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/reusable.yml
        "#},
    ] {
        similar_asserts::assert_eq!(actual: scheduled_runners(text), expected: None, "{text}");
    }
}
