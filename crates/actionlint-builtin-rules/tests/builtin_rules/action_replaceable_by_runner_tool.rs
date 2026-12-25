use indoc::{formatdoc, indoc};

use crate::common::{ProjectFixture, findings};

const RULE: &str = "action-replaceable-by-runner-tool";

/// The inputs follow the [`action.yml`][action] of the `stable` branch.
///
/// [action]: https://github.com/dtolnay/rust-toolchain/blob/e3de266d830a87de7ef0d2a8fd0427848d6e58f1/action.yml
const DTOLNAY_RUST_TOOLCHAIN_AT_STABLE: &str = indoc! {r#"
    name: rustup toolchain install
    description: Install the Rust toolchain
    inputs:
      toolchain:
        required: false
        default: stable
      targets:
        required: false
      target:
        required: false
      components:
        required: false
    runs:
      using: composite
      steps:
        - run: rustup toolchain install
          shell: bash
"#};

/// The inputs follow the [`action.yml`][action] of `v1`.
///
/// [action]: https://github.com/actions-rs/toolchain/blob/16499b5e05bf2e26879000db0c1d13f7e13fa3af/action.yml
const ACTIONS_RS_TOOLCHAIN: &str = indoc! {r#"
    name: rust-toolchain
    description: Install the Rust toolchain
    inputs:
      toolchain:
        required: false
      target:
        required: false
      default:
        default: false
      override:
        default: false
      profile:
        required: false
      components:
        required: false
    runs:
      using: node12
      main: dist/index.js
"#};

fn help_texts(workflow: &str) -> Vec<String> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", workflow);
    for (owner, repository, git_ref, manifest) in [
        (
            "dtolnay",
            "rust-toolchain",
            "stable",
            DTOLNAY_RUST_TOOLCHAIN_AT_STABLE,
        ),
        ("actions-rs", "toolchain", "v1", ACTIONS_RS_TOOLCHAIN),
    ] {
        let uses = format!("{owner}/{repository}@{git_ref}");
        if workflow.contains(&uses) {
            fixture.remote_manifest(owner, repository, git_ref, &uses, manifest);
        }
    }
    findings(&fixture.build(), RULE)
        .into_iter()
        .map(|finding| finding.help.unwrap())
        .collect()
}

fn command_for(uses: &str, inputs: &str) -> Option<String> {
    help_texts(&formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: {uses}
                with: {inputs}
    "#})
    .pop()
    .map(|help| {
        help.trim_start_matches("run: ")
            .trim_end_matches(
                " (the action also sets CARGO_HOME, CARGO_INCREMENTAL=0 and CARGO_TERM_COLOR=always)",
            )
            .to_owned()
    })
}

#[test]
fn the_command_does_what_dtolnay_rust_toolchain_does_for_the_inputs_of_the_step() {
    for (inputs, command) in [
        (
            "{}",
            Some(
                "rustup toolchain install stable --profile minimal --no-self-update && rustup default stable",
            ),
        ),
        (
            "{ toolchain: nightly, components: \"rustfmt, clippy\" }",
            Some(
                "rustup toolchain install nightly --component rustfmt --component clippy --allow-downgrade --profile minimal --no-self-update && rustup default nightly",
            ),
        ),
        (
            "{ toolchain: 1.89.0, targets: wasm32-unknown-unknown }",
            Some(
                "rustup toolchain install 1.89.0 --target wasm32-unknown-unknown --profile minimal --no-self-update && rustup default 1.89.0",
            ),
        ),
        (
            "{ toolchain: nightly-2026-01-31, target: x86_64-pc-windows-msvc }",
            Some(
                "rustup toolchain install nightly-2026-01-31 --target x86_64-pc-windows-msvc --profile minimal --no-self-update && rustup default nightly-2026-01-31",
            ),
        ),
        (
            "{ toolchain: 1.65.0 }",
            Some(
                "rustup toolchain install 1.65.0 --profile minimal --no-self-update && rustup default 1.65.0",
            ),
        ),
        ("{ toolchain: '1.66' }", None),
        ("{ toolchain: 1.68.0 }", None),
        ("{ toolchain: 1.70.0 }", None),
        ("{ toolchain: 1.71.1 }", None),
        (
            "{ toolchain: '1.72' }",
            Some(
                "rustup toolchain install 1.72 --profile minimal --no-self-update && rustup default 1.72",
            ),
        ),
        ("{ toolchain: nightly-2023-07-31 }", None),
        (
            "{ toolchain: beta-2023-08-01 }",
            Some(
                "rustup toolchain install beta-2023-08-01 --profile minimal --no-self-update && rustup default beta-2023-08-01",
            ),
        ),
        ("{ toolchain: stable minus 8 releases }", None),
        ("{ toolchain: 1.9 }", None),
        ("{ toolchain: '1.10' }", None),
        ("{ toolchain: \"${{ matrix.rust }}\" }", None),
        ("{ toolchain: nightly-yesterday }", None),
        (
            "{ toolchain: 1.89 }",
            Some(
                "rustup toolchain install 1.89 --profile minimal --no-self-update && rustup default 1.89",
            ),
        ),
        ("{ toolchain: 1.90 }", None),
        ("{ components: \"rustfmt;id\" }", None),
        ("{ profile: full }", None),
        (
            "{ \"${{ insert }}\": \"${{ fromJSON(vars.INPUTS) }}\" }",
            None,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: command_for("dtolnay/rust-toolchain@stable", inputs).as_deref(),
            expected: command,
            "with: {inputs}"
        );
    }
}

#[test]
fn the_command_does_what_actions_rs_toolchain_does_for_the_inputs_of_the_step() {
    for (inputs, command) in [
        (
            "{ toolchain: stable }",
            Some("rustup toolchain install stable"),
        ),
        (
            "{ toolchain: nightly, override: true, default: true, profile: minimal, components: \"rustfmt, clippy\", target: wasm32-wasip2 }",
            Some(
                "rustup set profile minimal && rustup toolchain install nightly --component rustfmt --component clippy --allow-downgrade && rustup default nightly && rustup override set nightly && rustup target add --toolchain nightly wasm32-wasip2",
            ),
        ),
        ("{}", None),
        ("{ toolchain: stable, profile: tiny }", None),
        ("{ toolchain: stable, target: \"$(id)\" }", None),
        (
            "{ toolchain: stable, override: \"${{ inputs.override }}\" }",
            None,
        ),
        ("{ toolchain: stable, unknown: x }", None),
        ("{ toolchain: 1.90 }", None),
        (
            "{ toolchain: '1.90' }",
            Some("rustup toolchain install 1.90"),
        ),
        ("{ toolchain: 1.89 }", Some("rustup toolchain install 1.89")),
    ] {
        similar_asserts::assert_eq!(
            actual: command_for("actions-rs/toolchain@v1", inputs).as_deref(),
            expected: command,
            "with: {inputs}"
        );
    }
}

#[test]
fn the_finding_names_the_tool_and_the_action_at_the_uses_line() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: dtolnay/rust-toolchain@stable
        "#},
    );
    fixture.remote_manifest(
        "dtolnay",
        "rust-toolchain",
        "stable",
        "dtolnay/rust-toolchain@stable",
        DTOLNAY_RUST_TOOLCHAIN_AT_STABLE,
    );
    similar_asserts::assert_eq!(
        actual: findings(&fixture.build(), RULE)
            .iter()
            .map(|finding| (finding.text.as_str(), finding.message.as_str()))
            .collect::<Vec<_>>(),
        expected: [(
            "dtolnay/rust-toolchain@stable",
            "rustup on the runner image does the work of action \"dtolnay/rust-toolchain@stable\" in one run step",
        )]
    );
}

#[test]
fn a_step_that_the_command_cannot_replace_gives_no_finding() {
    let number_of_findings = |workflow_keys: &str, job_keys: &[&str], step_keys: &str| {
        let job_keys = job_keys.join("\n    ");
        help_texts(&formatdoc! {r#"
            on: push
            {workflow_keys}
            jobs:
              build:
                {job_keys}
                steps:
                  - uses: dtolnay/rust-toolchain@stable
                    {step_keys}
        "#})
        .len()
    };
    let env = "env: {}";
    let ubuntu: &[&str] = &["runs-on: ubuntu-latest"];
    for (workflow_keys, job_keys, step_keys, expected) in [
        (env, ubuntu, env, 1),
        (
            env,
            &[
                "runs-on: ${{ matrix.os }}",
                "strategy: { matrix: { os: [ubuntu-24.04, macos-15, windows-2025] } }",
            ],
            env,
            1,
        ),
        (
            env,
            &[
                "runs-on: ${{ matrix.os }}",
                "strategy: { matrix: { os: [ubuntu-24.04, ubuntu-slim] } }",
            ],
            env,
            0,
        ),
        (env, &["runs-on: ubuntu-slim"], env, 0),
        (env, &["runs-on: self-hosted"], env, 0),
        (env, &["runs-on: ${{ vars.RUNNER }}"], env, 0),
        (
            env,
            &["runs-on: { group: large, labels: ubuntu-latest }"],
            env,
            0,
        ),
        (env, &["runs-on: ubuntu-latest", "container: rust"], env, 0),
        (env, ubuntu, "id: rust", 0),
        ("defaults: { run: { shell: bash } }", ubuntu, env, 1),
        ("defaults: { run: { shell: python } }", ubuntu, env, 0),
        (
            "defaults: { run: { working-directory: sub } }",
            ubuntu,
            env,
            0,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: number_of_findings(workflow_keys, job_keys, step_keys),
            expected: expected,
            "{workflow_keys} {job_keys:?} {step_keys}"
        );
    }
}
