use std::path::Path;

use crate::in_memory_check::InMemoryFile;
use crate::in_memory_check::check_in_memory_files;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_project_loading::host_ports::RemoteRepositoryFiles;
use actionlint_project_loading::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use indoc::formatdoc;
use indoc::indoc;

use crate::editor_features::environment_variable_rename::environment_variable_rename;
use crate::editor_features::environment_variable_rename::refusal_message;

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
fn read_without_a_name_refuses_only_a_rename_from_or_to_reply() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              HEAD_REF: main
              REPLY: none
            steps:
              - run: |
                  read <<< changed
                  echo "$HEAD_REF $REPLY"
    "#};
    similar_asserts::assert_eq!(
        actual: [
            renamed(text, "      HEAD_", "BRANCH"),
            renamed(text, "      REP", "ANSWER"),
            renamed(text, "      HEAD_", "REPLY"),
        ],
        expected: [
            RenameAnswer::Renamed(text.replace("HEAD_REF", "BRANCH")),
            RenameAnswer::Refused(refusal(&RefusalCase::new(
                String::new(),
                "",
                "the run script on line 11 assigns or declares \"REPLY\"",
                "rename \"REPLY\" by hand where you know every reader",
            ))),
            RenameAnswer::Refused(refusal(&RefusalCase::new(
                String::new(),
                "",
                "\"REPLY\" is already declared or read on line 8, where \"HEAD_REF\" is visible",
                "choose a name that is free wherever the variable is visible",
            ))),
        ]
    );
}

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
fn a_listing_of_names_by_prefix_refuses_only_a_rename_from_or_to_that_prefix() {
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
                  echo "${!BASE_*}" "$HEAD_REF"
    "#};
    let refused = |answer: RenameAnswer| matches!(answer, RenameAnswer::Refused(_));
    similar_asserts::assert_eq!(
        actual: renamed(text, "      HEAD_", "BRANCH"),
        expected: RenameAnswer::Renamed(text.replace("HEAD_REF", "BRANCH"))
    );
    similar_asserts::assert_eq!(
        actual: refused(renamed(text, "      HEAD_", "BASE_REF")),
        expected: true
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
                  echo "$HEAD_REF"
    "#};
    similar_asserts::assert_eq!(
        actual: renamed(text, "      HEAD_", "BRANCH"),
        expected: with_occurrences_renamed(text, "HEAD_REF", &[0, 4], "BRANCH")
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
    let no_remote_files = |_policy, _directory: &Path| -> Box<dyn RemoteRepositoryFiles> {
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
        {OWNER_EXAMPLE}      - run: echo "${{{{ github.head_ref }}}}" ${{HEAD_REF}}
    "#};
    let RenameAnswer::Renamed(renamed_text) = renamed(&text, "      HEAD_", "SOURCE_BRANCH") else {
        panic!("the rename is accepted");
    };
    similar_asserts::assert_eq!(
        actual: (finding_codes(&text), finding_codes(&renamed_text)),
        expected: (
            vec!["untrusted-interpolation".to_owned()],
            vec!["untrusted-interpolation".to_owned()]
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

impl RefusalCase {
    fn new(
        text: String,
        cursor_after: &'static str,
        statement: &'static str,
        help: &'static str,
    ) -> Self {
        Self {
            text,
            cursor_after,
            new_name: None,
            statement,
            help,
        }
    }

    fn with_new_name(self, new_name: &'static str) -> Self {
        Self {
            new_name: Some(new_name),
            ..self
        }
    }
}

const JOB_PRELUDE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
"#};

const BY_HAND: &str = "rename \"HEAD_REF\" by hand where you know every reader";

const NO_HELP: &str = "";

fn refusal(case: &RefusalCase) -> String {
    if case.help == NO_HELP {
        return case.statement.to_owned();
    }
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
    let script_case = |script: &str, statement: &'static str| {
        RefusalCase::new(job(script), "      HEAD_", statement, BY_HAND)
    };
    vec![
        RefusalCase::new(
            job(indoc! {r#"
                    steps:
                      - run: echo "$HOME"
            "#}),
            "$HO",
            "no env block of this file declares \"HOME\"",
            "rename a variable at its declaration or at a use of a declared variable",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      INPUT_NAME: x
                    steps:
                      - run: echo "$INPUT_NAME"
            "#}),
            "  INPUT_",
            "the runner and actions read variables whose names start with \"INPUT_\"",
            "rename \"INPUT_NAME\" by hand where you know every reader",
        ),
        RefusalCase::new(
            job(BASE),
            "      HEAD_",
            "the runner and actions read variables whose names start with \"GITHUB_\"",
            "choose a new name without the prefix \"GITHUB_\"",
        )
        .with_new_name("GITHUB_REF_COPY"),
        RefusalCase::new(
            job(BASE),
            "      HEAD_",
            "\"A=B\" can't be an environment variable name, it contains \"=\"",
            NO_HELP,
        )
        .with_new_name("A=B"),
        RefusalCase::new(
            job(BASE),
            "      HEAD_",
            "a shell reads \"A-B\" as something other than one variable name",
            "a name starts with an ASCII letter or \"_\" and continues with ASCII letters, digits and \"_\"",
        )
        .with_new_name("A-B"),
        RefusalCase::new(
            job(BASE),
            "      HEAD_",
            "\"BASE_REF\" is already declared or read on line 8, where \"HEAD_REF\" is visible",
            "choose a name that is free wherever the variable is visible",
        )
        .with_new_name("BASE_REF"),
        RefusalCase::new(
            job(BASE),
            "      HEAD_",
            "\"OTHER\" is already declared or read on line 10, where \"HEAD_REF\" is visible",
            "choose a name that is free wherever the variable is visible",
        )
        .with_new_name("OTHER"),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - env:
                          NEW_REF: b
                        run: echo "$HEAD_REF"
            "#}),
            "      HEAD_",
            "\"NEW_REF\" is already declared or read on line 10, where \"HEAD_REF\" is visible",
            "choose a name that is free wherever the variable is visible",
        )
        .with_new_name("NEW_REF"),
        RefusalCase::new(
            job(indoc! {r#"
                    env: ${{ fromJSON(vars.JOB_ENV) }}
                    steps:
                      - env:
                          HEAD_REF: a
                        run: echo "$HEAD_REF"
            "#}),
            "      HEAD_",
            "\"NEW_REF\" is already declared or read on line 6, where \"HEAD_REF\" is visible",
            "choose a name that is free wherever the variable is visible",
        )
        .with_new_name("NEW_REF"),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                      ${{ insert }}: ${{ fromJSON(vars.MORE) }}
                    steps:
                      - run: echo "$HEAD_REF"
            "#}),
            "      HEAD_",
            "the env block on line 7 also takes keys from an expression",
            "write every key of that block as text",
        ),
        RefusalCase::new(
            job(STEP_ENVIRONMENT_FROM_AN_EXPRESSION),
            "      HEAD_",
            "the env block on line 9 takes keys from an expression and may declare \"HEAD_REF\"",
            "write every key of that block as text",
        ),
        RefusalCase::new(
            job(STEP_ENVIRONMENT_FROM_AN_EXPRESSION),
            "$HEAD_",
            "the env block on line 9 takes keys from an expression and may declare \"HEAD_REF\"",
            "write every key of that block as text",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env: &shared
                      HEAD_REF: a
                    steps:
                      - uses: actions/checkout@v4
                        with: *shared
            "#}),
            "      HEAD_",
            "the YAML anchor around line 7 is reused where the rename cannot follow it",
            "copy the anchored content to each place that reuses it",
        ),
        RefusalCase::new(
            indoc! {r#"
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
            "      HEAD_",
            "the text on line 10 is reused through a YAML alias, and \"HEAD_REF\" in it means different variables",
            "copy the anchored content to each place that reuses it",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    services:
                      db:
                        image: postgres:17
                        env:
                          HEAD_REF: secret
                    steps:
                      - run: echo hi
            "#}),
            "  HEAD_",
            "the service container on line 10 passes its env to the program of its image",
            BY_HAND,
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: fish {0}
                        run: echo $HEAD_REF
            "#},
            "the run script on line 10 runs under shell \"fish {0}\", whose script language the server does not know",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: pwsh
                        run: Write-Output $env:HEAD_REF
            "#},
            "the run script on line 10 is in pwsh, a language without a reader",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash -c {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash -c {0}\", where the step passes the script path as the command string",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash -c 'echo' {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash -c 'echo' {0}\", where the shell runs the command string after -c in place of the script",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash -s {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash -s {0}\", where the shell reads its commands from standard input",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash x.sh {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash x.sh {0}\", where the shell runs the file named before {0} in place of the script",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash -e
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash -e\", whose arguments hold no {0}",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: bash --help {0}
                        run: echo hi
            "#},
            "the run script on line 10 runs under shell \"bash --help {0}\", where --help or --version makes the shell exit before the script",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: python -c pass {0}
                        run: print(1)
            "#},
            "the run script on line 10 runs under shell \"python -c pass {0}\", where an option hands the interpreter a program in place of the script",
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
                          printenv HEAD_REF
            "#},
            "the run script on line 10 names \"HEAD_REF\" in a form the server cannot rename",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          jq -n '$ENV.HEAD_REF'
            "#},
            "the run script on line 10 names \"HEAD_REF\" in a form the server cannot rename",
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
                      - shell: python
                        run: |
                          import os
                          os.environ["HEAD_REF"] = "b"
            "#},
            "the run script on line 12 assigns or declares \"HEAD_REF\"",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: python
                        run: |
                          import os
                          print(os.environ["HEAD\x5fREF"])
            "#},
            "the run script on line 12 names \"HEAD_REF\" in a form the server cannot rename",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: eval "$COMMAND"
            "#},
            "the run script on line 9 evaluates code built at run time",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: env | sort
            "#},
            "the run script on line 9 runs a command that lists the environment",
        ),
        RefusalCase::new(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          if then
            "#}
            .to_owned(),
            "      HEAD_",
            "the run script on line 10 fails to parse: syntax error: empty then clause",
            "fix it, then rename again",
        ),
        RefusalCase::new(
            formatdoc! {r#"
                on: push
                permissions: {{}}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          echo {braces} "$HEAD_REF"
            "#, braces = "{".repeat(2001)},
            "      HEAD_",
            "the run script on line 10 leaves more than 2000 opening braces unclosed, too many to read",
            "rename \"HEAD_REF\" by hand where you know every reader",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: |
                          read -r "$key" <<< changed
            "#},
            "the run script on line 10 assigns a variable whose name is computed with \"read\"",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo "${!NAME}"
            "#},
            "the run script on line 9 expands a variable whose name another variable holds",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo "${!HEAD_*}"
            "#},
            "the run script on line 9 lists the variables whose names start with \"HEAD_\"",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo '$HEAD_REF' | LC_ALL=C envsubst
            "#},
            "the run script on line 9 reads a variable by a computed name",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: python
                        run: |
                          import os
                          print(os.environ[name])
            "#},
            "the run script on line 12 reads a variable by a computed name",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: python
                        run: |
                          import os
                          print(dict(os.environ))
            "#},
            "the run script on line 12 reads the whole environment",
        ),
        script_case(
            indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: unset "$name"
            "#},
            "the run script on line 9 unsets a variable whose name is computed",
        ),
        script_case(
            concat!(
                "env:\n",
                "  HEAD_REF: a\n",
                "steps:\n",
                "  - run: |\n",
                "      echo $HEA\\\n",
                "      D_REF\n",
            ),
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
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - shell: sh -o
                        run: echo "$HEAD_REF"
            "#}),
            "      HEAD_",
            "the run script on line 10 runs under a shell whose arguments stop it before it reads the script",
            "fix the shell, then rename again",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo '${{ toJSON(env) }}'
            "#}),
            "      HEAD_",
            "the expression on line 9 reads the whole env context",
            "read each variable by name, as in env.HEAD_REF",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: env[format('{0}_REF', 'HEAD')] == 'x'
                        run: echo hi
            "#}),
            "      HEAD_",
            "the expression on line 9 reads env with a computed key",
            "read each variable by name, as in env.HEAD_REF",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: ${{ env.HEAD_REF == }}
                        run: echo hi
            "#}),
            "      HEAD_",
            "the expression on line 9 has syntax errors",
            "fix it, then rename again",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: env.head_ref == 'x'
                        run: echo hi
            "#}),
            "      HEAD_",
            "the expression on line 9 reads env.head_ref, and Windows runners match it to \"HEAD_REF\"",
            "write env.HEAD_REF",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      "HEAD\u005FREF": a
                    steps:
                      - run: echo hi
            "#}),
            "\"HEAD",
            "\"HEAD_REF\" on line 7 is written with YAML escapes",
            "write the name as plain text",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - run: "echo \"$HEAD\u005FREF\""
            "#}),
            "      HEAD_",
            "\"HEAD_REF\" on line 9 is written with YAML escapes",
            "write the name as plain text",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - if: "env.HEAD\u005FREF == 'x'"
                        run: echo hi
            "#}),
            "      HEAD_",
            "\"HEAD_REF\" on line 9 is written with YAML escapes",
            "write the name as plain text",
        ),
        RefusalCase::new(
            job(indoc! {r#"
                    env:
                      HEAD_REF: a
                    steps:
                      - uses: actions/checkout@v4
                        run: echo hi
            "#}),
            "      HEAD_",
            "the step on line 9 has both or neither of run and uses",
            "fix it, then rename again",
        ),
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
        RefusalCase::new(
            indoc! {r#"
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
            "      HEAD_",
            "the run script on line 10 runs under shell \"bash -e 'x' {0}\" outside Linux and macOS runners, where the program decides the meaning of single quotes",
            BY_HAND,
        ),
        RefusalCase::new(
            indoc! {r#"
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
            "      HEAD_",
            "the run script on line 9 runs in the default shell of its runner, whose platform depends on a runs-on expression",
            BY_HAND,
        ),
        RefusalCase::new(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: my-runner
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo hi
            "#}
            .to_owned(),
            "      HEAD_",
            "the run script on line 9 runs in the default shell of its runner, whose runs-on labels name no known platform",
            BY_HAND,
        ),
        RefusalCase::new(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: [ubuntu-latest, windows-latest]
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo hi
            "#}
            .to_owned(),
            "      HEAD_",
            "the run script on line 9 runs in the default shell of its runner, whose runs-on labels name Windows and Linux or macOS",
            BY_HAND,
        ),
        RefusalCase::new(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    env:
                      HEAD_REF: a
                    steps:
                      - run: echo hi
            "#}
            .to_owned(),
            "      HEAD_",
            "the run script on line 8 runs in the default shell of its runner, and its job has no runs-on",
            BY_HAND,
        ),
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
fn scripts_in_every_language_with_a_reader_rename_their_reads() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          linux:
            runs-on: ubuntu-latest
            env:
              HEAD_REF: a
            steps:
              - shell: python
                run: |
                  import os
                  print(os.environ["HEAD_REF"], os.getenv('HEAD_REF'))
              - run: echo "$HEAD_REF $head_ref"
          windows:
            runs-on: windows-latest
            env:
              HEAD_REF: a
            steps:
              - shell: python
                run: |
                  import os
                  print(os.environ.get('HEAD_REF'))
    "#};
    similar_asserts::assert_eq!(
        actual: [
            renamed(text, "      HEAD_", "SOURCE_BRANCH"),
            renamed(text, "get('HEAD_", "SOURCE_BRANCH"),
        ],
        expected: [
            with_occurrences_renamed(text, "HEAD_REF", &[0, 1, 2, 3], "SOURCE_BRANCH"),
            with_occurrences_renamed(text, "HEAD_REF", &[4, 5], "SOURCE_BRANCH"),
        ]
    );
}

#[test]
fn a_script_under_a_shell_from_a_matrix_renames_when_every_value_has_a_reader() {
    let text = |shells: &str| {
        formatdoc! {r#"
            on: push
            permissions: {{}}
            jobs:
              test:
                strategy:
                  matrix:
                    shell: {shells}
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: ${{{{ matrix.shell }}}}
                env:
                  HEAD_REF: a
                steps:
                  - run: echo "$HEAD_REF"
        "#}
    };
    let readable = text("[bash, sh]");
    let partly_readable = text("[bash, 'fish {0}']");
    let empty = text("['']");
    similar_asserts::assert_eq!(
        actual: [
            renamed(&readable, "      HEAD_", "SOURCE_BRANCH"),
            renamed(&partly_readable, "      HEAD_", "SOURCE_BRANCH"),
            renamed(&empty, "      HEAD_", "SOURCE_BRANCH"),
        ],
        expected: [
            with_occurrences_renamed(&readable, "HEAD_REF", &[0, 1], "SOURCE_BRANCH"),
            RenameAnswer::Refused(formatdoc! {r#"
                the run script on line 15 runs under shell "fish {{0}}", whose script language the server does not know

                help: {BY_HAND}"#}),
            RenameAnswer::Refused(
                indoc! {"
                    the run script on line 15 never runs, and its job fails on an empty default shell

                    help: fix the shell, then rename again"}
                .to_owned()
            ),
        ]
    );
}

#[test]
fn a_windows_script_that_spells_the_name_in_another_case_refuses_the_rename() {
    let case = RefusalCase::new(
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: windows-latest
                env:
                  HEAD_REF: a
                steps:
                  - shell: python
                    run: import os; print(os.environ['head_ref'])
        "#}
        .to_owned(),
        "      HEAD_",
        "the run script on line 10 names \"head_ref\", and Windows runners match it to \"HEAD_REF\"",
        "write \"HEAD_REF\" in the script",
    );
    let (actual, expected) = refusal_answers(std::slice::from_ref(&case));
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_windows_script_that_assigns_the_name_in_another_case_refuses_the_rename() {
    let case = RefusalCase::new(
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: windows-latest
                env:
                  HEAD_REF: a
                steps:
                  - shell: python
                    run: import os; os.environ['head_ref'] = 'changed'; print(os.environ['HEAD_REF'])
        "#}
        .to_owned(),
        "      HEAD_",
        "the run script on line 10 names \"head_ref\", and Windows runners match it to \"HEAD_REF\"",
        "write \"HEAD_REF\" in the script",
    );
    let (actual, expected) = refusal_answers(std::slice::from_ref(&case));
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}
