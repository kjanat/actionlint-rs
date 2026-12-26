use crate::common::workflow_findings;
use indoc::indoc;

const RULE: &str = "inserted-mapping";

#[test]
fn an_empty_key_inserted_into_an_env_fails_the_job_or_the_step() {
    let found = workflow_findings(
        indoc! {r#"
            on: push
            env:
              ${{ insert }}: ${{ fromJSON('{"":"x"}') }}
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  ${{ insert }}: ${{ fromJSON('{"":"y"}') }}
                steps:
                  - run: echo
                    env:
                      ${{ insert }}: ${{ fromJSON(vars.ENVIRONMENT) }}
                  - run: echo
                    env:
                      ${{ insert }}: ${{ fromJSON('{"":"z"}') }}
        "#},
        RULE,
    );
    let wordings: Vec<(&str, &str, &str, Option<&str>)> = found
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    let help = None;
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [
            (
                "empty-key-in-inserted-mapping",
                "${{ fromJSON('{\"\":\"x\"}') }}",
                "the inserted mapping has an empty key, and the job fails",
                help,
            ),
            (
                "empty-key-in-inserted-mapping",
                "${{ fromJSON('{\"\":\"y\"}') }}",
                "the inserted mapping has an empty key, and the job fails",
                help,
            ),
            (
                "empty-key-in-inserted-mapping",
                "${{ fromJSON('{\"\":\"z\"}') }}",
                "the inserted mapping has an empty key, and the step fails",
                help,
            ),
        ]
    );
}
