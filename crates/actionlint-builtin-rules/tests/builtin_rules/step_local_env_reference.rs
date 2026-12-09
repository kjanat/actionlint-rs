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
    assert_eq!(
        reported(indoc! {r#"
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
        "#}),
        [
            (
                "env-declared-only-by-an-earlier-step".to_owned(),
                "env.FILE".to_owned(),
                "\"FILE\" is declared only in the env of the earlier step at line 9, and the runner keeps a step's env to that step, so env.FILE is empty here".to_owned(),
                Some("declare FILE in the job or workflow env, or write it to GITHUB_ENV in the earlier step".to_owned()),
            ),
            (
                "env-declared-only-by-an-earlier-step".to_owned(),
                "env['FILE']".to_owned(),
                "\"FILE\" is declared only in the env of the earlier step at line 9, and the runner keeps a step's env to that step, so env['FILE'] is empty here".to_owned(),
                Some("declare FILE in the job or workflow env, or write it to GITHUB_ENV in the earlier step".to_owned()),
            ),
        ]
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
        assert_eq!(reported(workflow), [], "{workflow}");
    }
}

#[test]
fn windows_runners_compare_names_without_case() {
    assert_eq!(
        reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: windows-latest
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.file }}
        "#})
        .into_iter()
        .map(|(_, text, _, _)| text)
        .collect::<Vec<_>>(),
        ["env.file"]
    );
    assert_eq!(
        reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: windows-latest
                env:
                  file: job.txt
                steps:
                  - run: echo hi
                    env:
                      FILE: artifact.txt
                  - run: echo ${{ env.FILE }}
        "#}),
        []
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
                shell: bash --rcfile "$GITHUB_ENV" {0}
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
        assert_eq!(reported(workflow), [], "{workflow}");
    }
}

#[test]
fn a_step_in_a_parallel_group_reads_the_steps_before_the_group() {
    assert_eq!(
        reported(indoc! {r#"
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
        ["env.FILE"]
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
    assert_eq!(found, []);
}
