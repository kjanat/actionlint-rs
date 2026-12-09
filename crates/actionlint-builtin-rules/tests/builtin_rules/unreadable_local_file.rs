use actionlint_project_model::ReferenceUnavailability;
use indoc::indoc;

use crate::common::{ProjectFixture, findings};

const RULE: &str = "unreadable-local-file";

#[test]
fn a_local_action_or_workflow_the_check_cannot_read_is_reported_at_its_uses() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./unreadable
                  - uses: ./missing
                  - uses: octo/act@v1
              call:
                uses: ./.github/workflows/unreadable.yml
        "#},
    );
    let unreadable = |detail: &str| ReferenceUnavailability::LocalFileUnreadable {
        detail: detail.to_owned(),
    };
    fixture.record_unavailable(
        "./unreadable",
        &unreadable("repo/unreadable/action.yml: permission denied"),
    );
    fixture.record_nothing_found("./missing");
    fixture.record_unavailable(
        "octo/act@v1",
        &ReferenceUnavailability::RetrievalFailed {
            detail: "the server answered with status 503".to_owned(),
        },
    );
    fixture.record_unavailable(
        "./.github/workflows/unreadable.yml",
        &unreadable("repo/.github/workflows/unreadable.yml: the file is not UTF-8 text"),
    );
    let reported: Vec<(String, String, String, Option<String>)> = findings(&fixture.build(), RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
            (
                "local-action-unreadable".to_owned(),
                "./unreadable".to_owned(),
                "the check could not read local action \"./unreadable\": repo/unreadable/action.yml: permission denied".to_owned(),
                Some("make the file readable as UTF-8 text, then check again".to_owned()),
            ),
            (
                "local-workflow-unreadable".to_owned(),
                "./.github/workflows/unreadable.yml".to_owned(),
                "the check could not read local reusable workflow \"./.github/workflows/unreadable.yml\": repo/.github/workflows/unreadable.yml: the file is not UTF-8 text".to_owned(),
                Some("make the file readable as UTF-8 text, then check again".to_owned()),
            ),
        ]
    );
}
