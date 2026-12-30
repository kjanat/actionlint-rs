use crate::common::ProjectFixture;
use crate::common::findings_with_related_location_texts;
use crate::common::workflow_findings;
use indoc::indoc;

const RULE: &str = "step-local-env-reference";

fn reported(text: &str) -> Vec<(String, String, String, Option<String>)> {
    workflow_findings(text, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

#[test]
fn an_env_name_that_only_an_earlier_step_declares_is_empty_in_a_later_step() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - name: Show ${{ env.FILE }}
                    run: echo ${{ env['FILE'] }} ${{ env.file }}
        "#},
    );
    let actual: Vec<_> = findings_with_related_location_texts(&fixture.build(), RULE)
        .into_iter()
        .map(|reported| {
            (
                reported.finding.code,
                reported.finding.text,
                reported.finding.message,
                reported.finding.help,
                reported.related_location_texts,
            )
        })
        .collect();
    let declaration = vec![("workflow.yml".to_owned(), "FILE: artifact.txt".to_owned())];
    let help =
        "declare FILE in the job or workflow env, or write it to GITHUB_ENV in the earlier step";
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "env-declared-only-by-an-earlier-step".to_owned(),
                "env.FILE".to_owned(),
                "env.FILE is empty here, \"FILE\" is set only on an earlier step".to_owned(),
                Some(help.to_owned()),
                declaration.clone(),
            ),
            (
                "env-declared-only-by-an-earlier-step".to_owned(),
                "env['FILE']".to_owned(),
                "env['FILE'] is empty here, \"FILE\" is set only on an earlier step".to_owned(),
                Some(help.to_owned()),
                declaration,
            ),
        ],
    );
}

#[test]
fn each_reference_of_one_expression_is_compared_with_the_names_around_the_step() {
    similar_asserts::assert_eq!(
        actual: reported(indoc! {r#"
            on: push
            env:
              OF_THE_WORKFLOW: a
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  OF_THE_JOB: b
                steps:
                  - run: echo hi
                    env:
                      FIRST: c
                      OF_THE_WORKFLOW: c
                      OF_THE_JOB: c
                      OF_THE_STEP: c
                      LAST: c
                  - run: echo ${{ env.FIRST || env.OF_THE_WORKFLOW || env.OF_THE_JOB || env.OF_THE_STEP || env.LAST }}
                    env:
                      OF_THE_STEP: d
        "#})
        .into_iter()
        .map(|(_, text, _, _)| text)
        .collect::<Vec<_>>(),
        expected: ["env.FIRST", "env.LAST"]
    );
}

#[test]
fn a_name_the_job_declares_or_an_earlier_step_may_export_is_not_reported() {
    for workflow in [
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  FILE: job.txt
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "FILE=x" >> "$GITHUB_ENV"
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
                    env:
                      FILE: own.txt
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/github-script@v7
                    with:
                      FILE: input
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ false && env.FILE }}
        "#},
    ] {
        similar_asserts::assert_eq!(actual: reported(workflow), expected: [], "{workflow}");
    }
}

#[test]
fn windows_runners_compare_names_without_case() {
    similar_asserts::assert_eq!(
        actual: reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: windows-latest
                defaults:
                  run:
                    shell: bash
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.file }}
        "#})
        .into_iter()
        .map(|(_, text, _, _)| text)
        .collect::<Vec<_>>(),
        expected: ["env.file"]
    );
    similar_asserts::assert_eq!(
        actual: reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: windows-latest
                defaults:
                  run:
                    shell: bash
                env:
                  file: job.txt
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#}),
        expected: []
    );
}

#[test]
fn an_environment_the_check_cannot_list_stops_the_check() {
    for workflow in [
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                env: ${{ fromJSON(vars.ENVIRONMENT) }}
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/github-script@v7
                    with: ${{ fromJSON(vars.INPUTS) }}
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/github-script@v7
                    with:
                      ${{ insert }}: ${{ fromJSON(vars.INPUTS) }}
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            defaults:
              run:
                shell: ${{ vars.UNKNOWN_SHELL }}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ env.FILE }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/called.yml
        "#},
    ] {
        similar_asserts::assert_eq!(actual: reported(workflow), expected: [], "{workflow}");
    }
}

#[test]
fn a_step_in_a_parallel_group_reads_the_steps_before_the_group() {
    similar_asserts::assert_eq!(
        actual: reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - parallel:
                      - run: echo ${{ env.FILE }}
        "#})
        .into_iter()
        .map(|(_, text, _, _)| text)
        .collect::<Vec<_>>(),
        expected: ["env.FILE"]
    );
}

#[test]
fn composite_action_steps_are_not_checked() {
    let found = crate::common::manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo hi
                  shell: bash
                  env:
                    FILE: artifact.txt
                - run: echo ${{ env.FILE }}
                  shell: bash
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: found, expected: []);
}

#[test]
fn the_workflow_env_counts_in_every_job_and_a_job_env_in_its_own_job() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!("fixtures/env-names-around-the-steps-of-two-jobs-workflow.yml"))
            .into_iter()
            .map(|(_, text, _, _)| text)
            .collect::<Vec<_>>(),
        expected: ["env.IN_SECOND_JOB", "env.IN_FIRST_JOB"]
    );
}

#[test]
fn a_sibling_assignment_does_not_supply_the_value_of_an_env_expression() {
    let text = indoc!{r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo hi
                env:
                  BUILD: old
              - run: echo ${{ env.BUILD }}
                env:
                  BUILD: new
                  COPY: ${{ env.BUILD }}
    "#};
    similar_asserts::assert_eq!(
        actual: reported(text).into_iter().map(|(_, text, _, _)| text).collect::<Vec<_>>(),
        expected: ["env.BUILD"]
    );
}

#[test]
fn shell_arguments_that_read_a_file_do_not_export_variables() {
    let text = indoc!{r#"
        on: push
        defaults:
          run:
            shell: bash --rcfile "$GITHUB_ENV" {0}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo hi
                env:
                  FILE: artifact.txt
              - run: echo ${{ env.FILE }}
    "#};
    similar_asserts::assert_eq!(actual: reported(text).len(), expected: 1);
}
