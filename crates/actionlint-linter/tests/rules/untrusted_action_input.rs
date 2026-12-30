use crate::common::ProjectFixture;
use crate::common::findings;
use crate::common::texts;
use indoc::indoc;

const RULE: &str = "untrusted-action-input";
const CODE: &str = "untrusted-value-pasted-into-action-script";

const FORMAT_ACTION: &str =
    include_str!("fixtures/format-action-pasting-and-reading-inputs-action.yml");

fn findings_of_a_caller_passing(with: &str) -> Vec<(String, String, String)> {
    findings_of_a_caller_passing_to(FORMAT_ACTION, with)
}

fn findings_of_a_caller_passing_to(action: &str, with: &str) -> Vec<(String, String, String)> {
    let with: String = with
        .lines()
        .map(|line| format!("          {line}\n"))
        .collect();
    let workflow = format!(
        "{}{with}",
        include_str!("fixtures/caller-of-the-format-action-workflow.yml")
    );
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow);
    let action = fixture.manifest("format/action.yml", action);
    fixture.resolve_all_to_manifest("./format", action, "format");
    texts(&findings(&fixture.build(), RULE))
        .into_iter()
        .map(|(file, code, text)| (file.to_owned(), code.to_owned(), text.to_owned()))
        .collect()
}

fn finding(text: &str) -> (String, String, String) {
    ("workflow.yml".to_owned(), CODE.to_owned(), text.to_owned())
}

#[test]
fn an_untrusted_value_for_an_input_the_action_pastes_into_a_script_is_reported_at_the_caller() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing(indoc! {r#"
            extraArgs: --title ${{ github.event.pull_request.title }}
            derived: ${{ github.head_ref }}
        "#}),
        expected: [
            finding("github.event.pull_request.title"),
            finding("github.head_ref"),
        ]
    );
}

#[test]
fn an_untrusted_value_for_an_input_the_action_reads_as_data_or_compares_is_no_finding() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing(indoc! {r#"
            autofix: ${{ github.event.pull_request.title }}
            safe: ${{ github.event.pull_request.body }}
            extraArgs: ${{ github.sha }}
        "#}),
        expected: []
    );
}

#[test]
fn an_input_that_only_decides_between_literals_of_the_action_is_no_finding() {
    let action = include_str!("fixtures/format-action-deciding-between-literals-action.yml");
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            "flag: ${{ github.event.pull_request.title }}\n"
        ),
        expected: []
    );
}

#[test]
fn an_input_the_action_pastes_into_a_github_script_is_reported_at_the_caller() {
    let action = include_str!("fixtures/comment-action-pasting-into-github-script-action.yml");
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            "message: ${{ github.event.pull_request.title }}\n"
        ),
        expected: [finding("github.event.pull_request.title")]
    );
}

#[test]
fn an_input_forwarded_to_a_nested_action_that_pastes_it_is_reported_at_the_caller() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-passing-a-title-and-a-body-to-a-wrapper-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-forwarding-a-title-and-a-body-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-one-input-and-reading-another-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request.title")]
    );
}

#[test]
fn an_action_that_calls_itself_is_read_once() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-of-an-action-calling-itself-workflow.yml"),
    );
    let action = fixture.manifest(
        "loop/action.yml",
        include_str!("fixtures/action-calling-itself-action.yml"),
    );
    fixture.resolve_all_to_manifest("./loop", action, "loop");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request.title")]
    );
}

#[test]
fn an_input_only_in_a_case_branch_that_cannot_be_chosen_is_no_finding() {
    let action = include_str!("fixtures/format-action-with-case-branches-action.yml");
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            indoc! {r#"
                never: ${{ github.event.pull_request.title }}
                afterChosen: ${{ github.event.pull_request.title }}
                maybe: ${{ github.event.pull_request.body }}
            "#}
        ),
        expected: [finding("github.event.pull_request.body")]
    );
}

#[test]
fn an_action_that_calls_one_nested_action_twice_forwards_the_input_of_each_call() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!(
            "fixtures/caller-passing-a-title-and-a-body-to-a-twice-calling-wrapper-workflow.yml"
        ),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-calling-an-inner-action-twice-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-its-input-for-a-twice-calling-wrapper-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [
            ("workflow.yml", CODE, "github.event.pull_request.title"),
            ("workflow.yml", CODE, "github.event.pull_request.body"),
        ]
    );
}

#[test]
fn a_secret_for_an_input_the_action_pastes_into_a_script_is_reported_at_the_caller() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing(indoc! {r#"
            extraArgs: --token ${{ secrets.TOKEN }}
            safe: ${{ secrets.OTHER }}
        "#}),
        expected: [(
            "workflow.yml".to_owned(),
            "secret-pasted-into-action-script".to_owned(),
            "secrets.TOKEN".to_owned()
        )]
    );
}

#[test]
fn an_input_only_in_a_logical_operand_that_is_never_chosen_is_no_finding() {
    let action = include_str!("fixtures/format-action-with-logical-operands-action.yml");
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            indoc! {r#"
                afterTruthy: ${{ github.event.pull_request.title }}
                afterFalsy: ${{ github.event.pull_request.title }}
                chosen: ${{ github.event.pull_request.body }}
            "#}
        ),
        expected: [finding("github.event.pull_request.body")]
    );
}

#[test]
fn an_untrusted_default_forwarded_to_a_nested_action_that_pastes_it_is_reported_at_the_forward() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-omitting-an-input-with-an-untrusted-default-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-with-an-untrusted-default-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-an-input-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("wrapper/action.yml", CODE, "${{ inputs.title }}")]
    );
}

#[test]
fn a_secret_default_forwarded_to_a_nested_action_that_pastes_it_is_reported_at_the_forward() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-omitting-an-input-with-an-untrusted-default-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-with-a-secret-default-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-an-input-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [(
            "wrapper/action.yml",
            "secret-pasted-into-action-script",
            "${{ inputs.token }}"
        )]
    );
}

#[test]
fn a_property_of_a_forwarded_input_carries_the_input_to_the_nested_action() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-passing-an-untrusted-payload-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-forwarding-a-property-of-a-payload-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-an-input-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request")]
    );
}

#[test]
fn a_join_separator_is_pasted_only_between_the_elements_of_an_array() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            include_str!("fixtures/format-action-joining-with-input-separators-action.yml"),
            indoc! {r#"
                unused: ${{ github.event.pull_request.title }}
                listed: ${{ github.event.pull_request.body }}
            "#}
        ),
        expected: [finding("github.event.pull_request.body")]
    );
}

#[test]
fn an_environment_variable_that_holds_untrusted_input_is_reported_at_the_caller() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!(
            "fixtures/caller-passing-environment-variables-to-the-format-action-workflow.yml"
        ),
    );
    let action = fixture.manifest("format/action.yml", FORMAT_ACTION);
    fixture.resolve_all_to_manifest("./format", action, "format");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [
            ("workflow.yml", CODE, "${{ env.TITLE }}"),
            ("workflow.yml", "secret-pasted-into-action-script", "${{ env.TOKEN }}"),
        ]
    );
}

#[test]
fn each_finding_states_the_problem_in_a_short_statement_and_names_the_value_in_its_help() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!(
            "fixtures/caller-passing-environment-variables-to-the-format-action-workflow.yml"
        ),
    );
    let action = fixture.manifest("format/action.yml", FORMAT_ACTION);
    fixture.resolve_all_to_manifest("./format", action, "format");
    similar_asserts::assert_eq!(
        actual: findings(&fixture.build(), RULE)
            .into_iter()
            .map(|finding| (finding.message, finding.help))
            .collect::<Vec<_>>(),
        expected: [
            (
                "Action \"./format\" inserts input \"extraArgs\" into a script, where \"github.event.pull_request.title\" from variable \"title\" can run as code".to_owned(),
                Some("Use a version of the action that reads this input from an env variable".to_owned()),
            ),
            (
                "Action \"./format\" inserts input \"derived\" into a script, where error messages can show secret \"secrets.TOKEN\" from variable \"token\"".to_owned(),
                Some("Use a version of the action that reads this input from an env variable".to_owned()),
            ),
        ]
    );
}

#[test]
fn an_input_chosen_by_a_dynamic_index_carries_every_input_to_the_nested_action() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-choosing-an-input-of-a-dynamic-wrapper-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-forwarding-an-input-chosen-by-name-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-the-input-of-a-dynamic-wrapper-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request.title")]
    );
}

#[test]
fn an_object_filter_pastes_its_elements_only_through_join_to_json_or_an_index() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            include_str!("fixtures/format-action-filtering-object-inputs-action.yml"),
            indoc! {r#"
                payload: ${{ toJSON(github.event.pull_request) }}
                listed: ${{ github.event.pull_request.title }}
                indexed: ${{ github.event.pull_request.body }}
            "#}
        ),
        expected: [
            finding("github.event.pull_request.title"),
            finding("github.event.pull_request.body"),
        ]
    );
}

#[test]
fn an_input_forwarded_through_the_env_of_a_step_reaches_the_nested_action() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-passing-a-title-to-an-env-forwarding-wrapper-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-forwarding-an-input-through-step-env-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-the-input-of-an-env-forwarding-wrapper-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request.title")]
    );
}

#[test]
fn a_step_output_from_untrusted_input_is_reported_at_the_caller() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-passing-step-outputs-to-the-format-action-workflow.yml"),
    );
    let action = fixture.manifest("format/action.yml", FORMAT_ACTION);
    fixture.resolve_all_to_manifest("./format", action, "format");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "${{ steps.read.outputs.title }}")]
    );
}

#[test]
fn the_consumer_environment_cannot_taint_a_producer_output() {
    let mut fixture = ProjectFixture::new();
    let workflow = include_str!(
        "fixtures/caller-passing-step-outputs-to-the-format-action-workflow.yml"
    )
    .replacen(
        "TITLE: ${{ github.event.pull_request.title }}",
        "TITLE: safe",
        1,
    )
    .replace(
        "- uses: ./format",
        "- uses: ./format\n        env:\n          TITLE: ${{ github.event.pull_request.title }}",
    );
    fixture.workflow("workflow.yml", &workflow);
    let action = fixture.manifest("format/action.yml", FORMAT_ACTION);
    fixture.resolve_all_to_manifest("./format", action, "format");
    similar_asserts::assert_eq!(actual: texts(&findings(&fixture.build(), RULE)), expected: []);
}
