use std::path::Path;

use actionlint::source_text::ByteOffset;
use actionlint::{InMemoryFile, InMemoryRemoteRepositoryFiles, check_in_memory_files};
use indoc::{formatdoc, indoc};

use crate::environment_variable_rename::{environment_variable_rename, refusal_message};

const WORKFLOW_PATH: &str = "/repository/.github/workflows/rename.yml";
const ACTION_PATH: &str = "/repository/actions/setup/action.yml";

#[derive(Debug, PartialEq, Eq)]
enum RenameAnswer {
    Renamed(String),
    NothingToRename,
    Refused(String),
}

fn rename_at(path: &str, text: &str, cursor_after: &str, new_name: Option<&str>) -> RenameAnswer {
    let start = text
        .find(cursor_after)
        .unwrap_or_else(|| panic!("{cursor_after:?} is in the text"));
    let cursor = ByteOffset::from_usize(start + cursor_after.len()).unwrap();
    match environment_variable_rename(Path::new(path), text, cursor, new_name) {
        Ok(None) => RenameAnswer::NothingToRename,
        Err(refusal) => RenameAnswer::Refused(refusal_message(&refusal)),
        Ok(Some(rename)) => {
            let mut spans = rename.edits;
            spans.sort_by_key(|span| std::cmp::Reverse(span.start()));
            let mut renamed = text.to_owned();
            for span in spans {
                renamed.replace_range(
                    span.start().to_usize()..span.end().to_usize(),
                    new_name.unwrap_or(&rename.variable),
                );
            }
            RenameAnswer::Renamed(renamed)
        }
    }
}

fn renamed(text: &str, cursor_after: &str, new_name: &str) -> RenameAnswer {
    rename_at(WORKFLOW_PATH, text, cursor_after, Some(new_name))
}

fn with_occurrences_renamed(
    text: &str,
    name: &str,
    chosen: &[usize],
    new_name: &str,
) -> RenameAnswer {
    let mut renamed = String::new();
    let mut rest = text;
    let mut occurrence = 0;
    while let Some(start) = rest.find(name) {
        renamed.push_str(&rest[..start]);
        renamed.push_str(if chosen.contains(&occurrence) {
            new_name
        } else {
            name
        });
        rest = &rest[start + name.len()..];
        occurrence += 1;
    }
    renamed.push_str(rest);
    RenameAnswer::Renamed(renamed)
}

const OWNER_EXAMPLE: &str = indoc! {r#"
    on: pull_request
    permissions: {}
    jobs:
      update:
        runs-on: ubuntu-latest
        timeout-minutes: 5
        env:
          HEAD_REF: ${{ github.head_ref }}
        steps:
          - run: |
              if [[ "${HEAD_REF#renovate/}" != "${HEAD_REF}" ]]; then
                echo "updating ${HEAD_REF}"
              fi
"#};

#[test]
fn renaming_at_the_declaration_or_at_a_script_read_renames_the_key_and_every_read() {
    let all_renamed = RenameAnswer::Renamed(OWNER_EXAMPLE.replace("HEAD_REF", "SOURCE_BRANCH"));
    similar_asserts::assert_eq!(
        actual: [
            renamed(OWNER_EXAMPLE, "      HEAD_", "SOURCE_BRANCH"),
            renamed(OWNER_EXAMPLE, "${HEAD_", "SOURCE_BRANCH"),
        ],
        expected: [
            RenameAnswer::Renamed(OWNER_EXAMPLE.replace("HEAD_REF", "SOURCE_BRANCH")),
            all_renamed,
        ]
    );
}

#[test]
fn single_quotes_comments_and_quoted_here_documents_stay() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              HEAD_REF: main
            steps:
              - run: |
                  echo '$HEAD_REF'
                  # $HEAD_REF
                  cat <<'EOF'
                  $HEAD_REF
                  EOF
                  jq -n '$ENV.HEAD_REF'
                  echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "      HEAD_", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 5], "BRANCH")
    );
}

#[test]
fn a_step_variable_shadows_the_job_variable_of_the_same_name() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              HEAD_REF: job
            steps:
              - env:
                  HEAD_REF: step
                run: echo "$HEAD_REF"
              - run: echo "$HEAD_REF"
          other:
            runs-on: ubuntu-latest
            steps:
              - env: ${{ fromJSON(vars.STEP_ENV) }}
                if: env.head_ref == 'x'
                run: echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: [
            renamed(text, "$HEAD_", "INNER"),
            renamed(text, "      HEAD_", "OUTER"),
        ],
        expected: [
            with_occurrences_renamed(text, "HEAD_REF", &[1, 2], "INNER"),
            with_occurrences_renamed(text, "HEAD_REF", &[0, 3], "OUTER"),
        ]
    );
}

#[test]
fn a_workflow_variable_renames_inside_the_file_when_a_job_calls_a_reusable_workflow() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        env:
          HEAD_REF: main
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo "$HEAD_REF"
          call:
            uses: ./.github/workflows/called.yml
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "  HEAD_", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 1], "BRANCH")
    );
}

#[test]
fn an_env_block_reused_through_a_yaml_alias_renames_the_reads_of_every_job_that_uses_it() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          first:
            runs-on: ubuntu-latest
            env: &shared
              HEAD_REF: main
            steps:
              - run: echo "$HEAD_REF"
          second:
            runs-on: ubuntu-latest
            env: *shared
            steps:
              - run: echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "      HEAD_", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 1, 2], "BRANCH")
    );
}

#[test]
fn containers_and_services_in_other_forms_leave_the_rename_of_a_workflow_variable_intact() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        env:
          HEAD_REF: main
        jobs:
          image:
            runs-on: ubuntu-latest
            container: alpine:3
            services:
              cache: redis:7
            steps:
              - run: echo "$HEAD_REF"
          chosen:
            runs-on: ubuntu-latest
            container: ${{ vars.IMAGE }}
            services: ${{ fromJSON(vars.SERVICES) }}
            steps:
              - uses: actions/checkout@v4
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "  HEAD_", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 1], "BRANCH")
    );
}

#[test]
fn expression_reads_in_conditions_inputs_outputs_and_index_access_are_renamed() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              'HEAD_REF': main
            outputs:
              branch: ${{ env.HEAD_REF }}
            steps:
              - if: env.HEAD_REF != 'main'
                uses: actions/checkout@v4
                with:
                  ref: ${{ env['HEAD_REF'] }}
              - env:
                  COPY: ${{ env.HEAD_REF }}
                run: echo "${{ env.HEAD_REF }}" "${{ format('{0}', 'text') }}"
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "if: env.HEAD", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 1, 2, 3, 4, 5], "BRANCH")
    );
}

#[test]
fn a_job_container_variable_reaches_the_scripts_of_the_job_after_the_step_environment() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            container:
              image: alpine:3
              env:
                HEAD_REF: container
            steps:
              - run: echo "$HEAD_REF"
              - env:
                  HEAD_REF: step
                run: echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "    HEAD_", "IMAGE_REF"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 1], "IMAGE_REF")
    );
}

#[test]
fn a_composite_action_step_variable_is_renamed_in_its_script() {
    let text = indoc! {r#"
        name: Setup
        description: Set up
        outputs:
          branch:
            value: ${{ env.HEAD_REF }}
        runs:
          using: composite
          steps:
            - env:
                HEAD_REF: main
              shell: bash
              run: echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: rename_at(ACTION_PATH, text, "$HEAD_", Some("BRANCH")),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[1, 2], "BRANCH")
    );
}

#[test]
fn an_empty_run_keeps_the_rename_of_the_key() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              HEAD_REF: main
            steps:
              - run:
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "  HEAD_", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0], "BRANCH")
    );
}

fn finding_codes(text: &str) -> Vec<String> {
    let no_remote_files =
        |_policy, _directory: &Path| -> Box<dyn actionlint::RemoteRepositoryFiles> {
            Box::new(InMemoryRemoteRepositoryFiles::new())
        };
    let projects = check_in_memory_files(
        &[InMemoryFile {
            path: ".github/workflows/rename.yml".to_owned(),
            text: text.to_owned(),
        }],
        None,
        &no_remote_files,
    )
    .unwrap();
    projects
        .iter()
        .flat_map(|checked| &checked.analysis.diagnostics)
        .map(|diagnostic| diagnostic.code().as_str().to_owned())
        .collect()
}

#[test]
fn the_renamed_workflow_has_the_findings_of_the_original() {
    let text = formatdoc! {r#"
        {OWNER_EXAMPLE}      - run: echo ${{HEAD_REF}}
    "#};
    let RenameAnswer::Renamed(renamed_text) = renamed(&text, "      HEAD_", "SOURCE_BRANCH") else {
        panic!("the rename is accepted");
    };
    similar_asserts::assert_eq!(
        actual: (finding_codes(&text), finding_codes(&renamed_text)),
        expected: (
            vec!["shellcheck-information".to_owned()],
            vec!["shellcheck-information".to_owned()]
        )
    );
}

#[test]
fn a_position_without_a_variable_and_a_text_that_is_no_document_rename_nothing() {
    similar_asserts::assert_eq!(
        actual: [
            rename_at(WORKFLOW_PATH, OWNER_EXAMPLE, "o", None),
            rename_at(WORKFLOW_PATH, "on: [push\n", "o", None),
        ],
        expected: [RenameAnswer::NothingToRename, RenameAnswer::NothingToRename]
    );
}

struct RefusalCase {
    text: String,
    cursor_after: &'static str,
    new_name: Option<&'static str>,
    statement: &'static str,
    help: &'static str,
}

const JOB_PRELUDE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
"#};

const BY_HAND: &str = "rename \"HEAD_REF\" by hand where you know every reader";

fn refusal(case: &RefusalCase) -> String {
    formatdoc! {r#"
        {statement}

        help: {help}"#,
        statement = case.statement,
        help = case.help,
    }
}

fn job(body: &str) -> String {
    let indented: String = body
        .split_inclusive('\n')
        .map(|line| format!("    {line}"))
        .collect();
    format!("{JOB_PRELUDE}{indented}")
}

fn refusal_cases() -> Vec<RefusalCase> {
    let script_case = |script: &str, statement: &'static str| RefusalCase {
        text: job(script),
        cursor_after: "      HEAD_",
        new_name: None,
        statement,
        help: BY_HAND,
    };
    vec![
        RefusalCase {
            text: job(indoc! {r#"
                    steps:
                      - run: echo "$HOME"
            "#}),
            cursor_after: "$HO",
            new_name: None,
            statement: "no env block of this file declares \"HOME\"",
            help: "rename a variable at its declaration or at a use of a declared variable",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      INPUT_NAME: x
                    steps:
                      - run: echo "$INPUT_NAME"
            "#}),
            cursor_after: "  INPUT_",
            new_name: None,
            statement: "the runner and actions read variables whose names start with \"INPUT_\"",
            help: "rename \"INPUT_NAME\" by hand where you know every reader",
        },
        RefusalCase {
            text: job(BASE),
            cursor_after: "      HEAD_",
            new_name: Some("GITHUB_REF_COPY"),
            statement: "the runner and actions read variables whose names start with \"GITHUB_\"",
            help: "choose a new name without the prefix \"GITHUB_\"",
        },
        RefusalCase {
            text: job(BASE),
            cursor_after: "      HEAD_",
            new_name: Some("A=B"),
            statement: "environment variable name \"A=B\" contains \"=\"",
            help: "a name cannot contain \"&\", \"=\", U+0020 or U+0009",
        },
        RefusalCase {
            text: job(BASE),
            cursor_after: "      HEAD_",
            new_name: Some("A-B"),
            statement: "a shell reads \"A-B\" as something other than one variable name",
            help: "a name starts with an ASCII letter or \"_\" and continues with ASCII letters, digits and \"_\"",
        },
        RefusalCase {
            text: job(BASE),
            cursor_after: "      HEAD_",
            new_name: Some("BASE_REF"),
            statement: "\"BASE_REF\" is already declared or read on line 8, where \"HEAD_REF\" is visible",
            help: "choose a name that is free wherever the variable is visible",
        },
        RefusalCase {
            text: job(BASE),
            cursor_after: "      HEAD_",
            new_name: Some("OTHER"),
            statement: "\"OTHER\" is already declared or read on line 10, where \"HEAD_REF\" is visible",
            help: "choose a name that is free wherever the variable is visible",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - env:
                          NEW_REF: b
                        run: echo "$HEAD_REF"
            "#}),
            cursor_after: "      HEAD_",
            new_name: Some("NEW_REF"),
            statement: "\"NEW_REF\" is already declared or read on line 10, where \"HEAD_REF\" is visible",
            help: "choose a name that is free wherever the variable is visible",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env: ${{ fromJSON(vars.JOB_ENV) }}
                    steps:
                      - env:
                          HEAD_REF: a
                        run: echo "$HEAD_REF"
            "#}),
            cursor_after: "      HEAD_",
            new_name: Some("NEW_REF"),
            statement: "\"NEW_REF\" is already declared or read on line 6, where \"HEAD_REF\" is visible",
            help: "choose a name that is free wherever the variable is visible",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                      ${{ insert }}: ${{ fromJSON(vars.MORE) }}
                    steps:
                      - run: echo "$HEAD_REF"
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the env block on line 7 also takes keys from an expression",
            help: "write every key of that block as text",
        },
        RefusalCase {
            text: job(STEP_ENVIRONMENT_FROM_AN_EXPRESSION),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the env block on line 9 takes keys from an expression and may declare \"HEAD_REF\"",
            help: "write every key of that block as text",
        },
        RefusalCase {
            text: job(STEP_ENVIRONMENT_FROM_AN_EXPRESSION),
            cursor_after: "$HEAD_",
            new_name: None,
            statement: "the env block on line 9 takes keys from an expression and may declare \"HEAD_REF\"",
            help: "write every key of that block as text",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env: &shared
                      HEAD_REF: a
                    steps:
                      - uses: actions/checkout@v4
                        with: *shared
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the YAML anchor around line 7 is reused where the rename cannot follow it",
            help: "copy the anchored content to each place that reuses it",
        },
        RefusalCase {
            text: indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    env:
                      HEAD_REF: a
                    steps:
                      - &step
                        run: echo "$HEAD_REF"
                  other:
                    runs-on: ubuntu-latest
                    steps:
                      - *step
            "#}
            .to_owned(),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the text on line 10 is reused through a YAML alias, and \"HEAD_REF\" in it means different variables",
            help: "copy the anchored content to each place that reuses it",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    services:
                      db:
                        image: postgres:17
                        env:
                          HEAD_REF: secret
                    steps:
                      - run: echo hi
            "#}),
            cursor_after: "  HEAD_",
            new_name: None,
            statement: "the service container on line 10 passes its env to the program of its image",
            help: BY_HAND,
        },
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: pwsh
                        run: echo $env:HEAD_REF
            "#},
            "the run script on line 10 runs in \"pwsh\", and the server parses only bash and sh",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash -c {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash -c {0}\", which reads no script file from {0}",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: sh -o pipefail {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"sh -o pipefail {0}\", whose options lie outside the options the server knows for that shell",
        ),
        script_case(
            indoc! {r#"
                    defaults:
                      run: ${{ fromJSON(vars.RUN_DEFAULTS) }}
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo hi
            "#},
            "the run script on line 11 runs under run defaults written as an expression",
        ),
        script_case(
            indoc! {r#"
                    container: ${{ vars.IMAGE }}
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo hi
            "#},
            "the run script on line 10 runs in a job whose container image is an expression or missing",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          unset "$name"
            "#},
            "the run script on line 10 unsets a variable whose name is computed",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: ${{ vars.SHELL }}
                        run: echo hi
            "#},
            "the run script on line 10 runs under a shell chosen by an expression",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: ${{ vars.SCRIPT }}
            "#},
            "the run script on line 9 comes from an expression",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          HEAD_REF=b
                          echo "$HEAD_REF"
            "#},
            "the run script on line 10 assigns or declares \"HEAD_REF\"",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          echo "${!name}"
            "#},
            "the run script on line 10 reads a variable through an indirect expansion",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          printenv HEAD_REF
            "#},
            "the run script on line 10 runs \"printenv\", which reads variables by name",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          declare -p
            "#},
            "the run script on line 10 lists variables with \"declare\"",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          [[ -v HEAD_REF ]]
            "#},
            "the run script on line 10 names \"HEAD_REF\" in a form the server cannot rename",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo ${{ github.event_name == 'push' && '$HEAD_REF' || '' }}
            "#},
            "an expression on line 9 writes \"HEAD_REF\" into the run script as text",
        ),
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: sh -o
                        run: echo "$HEAD_REF"
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the run script on line 10 runs under a shell whose arguments stop it before it reads the script",
            help: "fix the shell, then rename again",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          echo "$HEAD_REF
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the run script on line 10 fails to parse, and ShellCheck reports SC1073 \"Couldn't parse this double quoted string. Fix to allow more checks.\"",
            help: "fix the script, then rename again",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo '${{ toJSON(env) }}'
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the expression on line 9 reads the whole env context",
            help: "read each variable by name, as in env.HEAD_REF",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: env[format('{0}_REF', 'HEAD')] == 'x'
                        run: echo hi
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the expression on line 9 reads env with a computed key",
            help: "read each variable by name, as in env.HEAD_REF",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: ${{ env.HEAD_REF == }}
                        run: echo hi
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the expression on line 9 has syntax errors",
            help: "fix it, then rename again",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: env.head_ref == 'x'
                        run: echo hi
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the expression on line 9 reads env.head_ref, and Windows runners match it to \"HEAD_REF\"",
            help: "write env.HEAD_REF",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      "HEAD\u005FREF": a
                    steps:
                      - run: echo hi
            "#}),
            cursor_after: "\"HEAD",
            new_name: None,
            statement: "\"HEAD_REF\" on line 7 is written with YAML escapes",
            help: "write the name as plain text",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: "echo \"$HEAD\u005FREF\""
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "\"HEAD_REF\" on line 9 is written with YAML escapes",
            help: "write the name as plain text",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: "env.HEAD\u005FREF == 'x'"
                        run: echo hi
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "\"HEAD_REF\" on line 9 is written with YAML escapes",
            help: "write the name as plain text",
        },
        RefusalCase {
            text: job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - uses: actions/checkout@v4
                        run: echo hi
            "#}),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the step on line 9 has both or neither of run and uses",
            help: "fix it, then rename again",
        },
    ]
}

const BASE: &str = indoc! {r#"
        env:
          HEAD_REF: a
          BASE_REF: b
        steps:
          - run: echo "$HEAD_REF $OTHER"
"#};

const STEP_ENVIRONMENT_FROM_AN_EXPRESSION: &str = indoc! {r#"
        env:
          HEAD_REF: a
        steps:
          - env: ${{ fromJSON(vars.STEP_ENV) }}
            run: echo "$HEAD_REF"
"#};

fn refusal_answers(cases: &[RefusalCase]) -> (Vec<RenameAnswer>, Vec<RenameAnswer>) {
    cases
        .iter()
        .map(|case| {
            (
                rename_at(WORKFLOW_PATH, &case.text, case.cursor_after, case.new_name),
                RenameAnswer::Refused(refusal(case)),
            )
        })
        .unzip()
}

#[test]
fn each_refusal_names_what_blocks_the_rename() {
    let (actual, expected) = refusal_answers(&refusal_cases());
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn shells_of_windows_and_unknown_runners_refuse_the_rename() {
    let cases = [
        RefusalCase {
            text: indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: windows-latest
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash -e 'x' {0}
                        run: echo hi
            "#}
            .to_owned(),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the run script on line 10 runs under shell \"bash -e 'x' {0}\" outside Linux and macOS runners, where the program decides the meaning of single quotes",
            help: BY_HAND,
        },
        RefusalCase {
            text: indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: ${{ vars.RUNNER }}
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo hi
            "#}
            .to_owned(),
            cursor_after: "      HEAD_",
            new_name: None,
            statement: "the run script on line 9 runs in the default shell of a runner of unknown platform",
            help: BY_HAND,
        },
    ];
    let (actual, expected) = refusal_answers(&cases);
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_composite_action_step_without_a_shell_refuses_the_rename() {
    let text = indoc! {r#"
        name: Setup
        description: Set up
        runs:
          using: composite
          steps:
            - env:
                HEAD_REF: main
              run: echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: rename_at(ACTION_PATH, text, "    HEAD_", None),
        expected: RenameAnswer::Refused(formatdoc! {r#"
            the run script on line 8 belongs to a composite action step without a shell

            help: {BY_HAND}"#})
    );
}

#[test]
fn the_default_shell_of_a_windows_runner_refuses_the_rename() {
    let case = RefusalCase {
        text: indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: windows-latest
                env:
                  HEAD_REF: a
                steps:
                  - run: echo hi
        "#}
        .to_owned(),
        cursor_after: "      HEAD_",
        new_name: None,
        statement: "the run script on line 9 runs in the default shell of a Windows runner, PowerShell",
        help: BY_HAND,
    };
    let (actual, expected) = refusal_answers(std::slice::from_ref(&case));
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}
