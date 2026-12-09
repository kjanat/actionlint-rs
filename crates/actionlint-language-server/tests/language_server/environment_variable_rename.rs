use indoc::{formatdoc, indoc};
use lsp_server::RequestId;
use serde_json::{Value, json};

use actionlint::source_text::ColumnUnit;
use actionlint::{InMemoryFile, InMemoryFileSystem, check_in_memory_files};
use actionlint_language_server::ServerExit;

use super::{Client, ReplaceableFileSystem, no_remote_files, run_server};

const RENAME_URI: &str = "file:///repository/.github/workflows/rename.yml";
const REQUEST_FAILED: i32 = -32803;
const INVALID_PARAMS: i32 = -32602;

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

fn response_to(client: &Client, id: &RequestId) -> Value {
    let id = serde_json::to_value(id).unwrap();
    loop {
        let message = client.receive();
        if message.get("id") == Some(&id) && message.get("method").is_none() {
            return message;
        }
    }
}

fn utf16_position(text: &str, offset: usize) -> Value {
    let before = &text[..offset];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    json!({
        "line": before.matches('\n').count(),
        "character": before[line_start..].encode_utf16().count()
    })
}

fn position_after(text: &str, needle: &str) -> Value {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is in the text"));
    utf16_position(text, start + needle.len())
}

fn byte_offset_of(text: &str, position: &Value) -> usize {
    let line = usize::try_from(position["line"].as_u64().unwrap()).unwrap();
    let character = usize::try_from(position["character"].as_u64().unwrap()).unwrap();
    let line_start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let mut units = 0;
    for (offset, character_in_line) in text[line_start..].char_indices() {
        if units >= character {
            return line_start + offset;
        }
        units += character_in_line.len_utf16();
    }
    text.len()
}

fn edit_of(text: &str, start: usize, length: usize, new_text: &str) -> Value {
    json!({
        "range": { "start": utf16_position(text, start), "end": utf16_position(text, start + length) },
        "newText": new_text
    })
}

fn edits_of_occurrences(text: &str, name: &str, chosen: &[usize], new_name: &str) -> Vec<Value> {
    text.match_indices(name)
        .enumerate()
        .filter(|(index, _)| chosen.contains(index))
        .map(|(_, (start, _))| edit_of(text, start, name.len(), new_name))
        .collect()
}

fn versioned_edit(uri: &str, version: i32, edits: Vec<Value>) -> Value {
    json!({
        "documentChanges": [{ "textDocument": { "uri": uri, "version": version }, "edits": edits }]
    })
}

fn applied(text: &str, edits: &Value) -> String {
    let mut ranges: Vec<(usize, usize, String)> = edits
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| {
            (
                byte_offset_of(text, &edit["range"]["start"]),
                byte_offset_of(text, &edit["range"]["end"]),
                edit["newText"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    ranges.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut changed = text.to_owned();
    for (start, end, new_text) in ranges {
        changed.replace_range(start..end, &new_text);
    }
    changed
}

fn prepare_rename(client: &mut Client, uri: &str, position: Value) -> Value {
    let id = client.request(
        "textDocument/prepareRename",
        json!({ "textDocument": { "uri": uri }, "position": position }),
    );
    response_to(client, &id)
}

fn rename(client: &mut Client, uri: &str, position: Value, new_name: &str) -> Value {
    let id = client.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": uri }, "position": position, "newName": new_name }),
    );
    response_to(client, &id)
}

fn with_rename_session(capabilities: Value, script: impl FnOnce(&mut Client)) {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let exit = run_server(&file_system, |client| {
        let initialized =
            client.initialize(json!({ "processId": null, "capabilities": capabilities }));
        assert_eq!(
            initialized["capabilities"]["renameProvider"],
            json!({ "prepareProvider": true })
        );
        script(client);
        let id = client.request("shutdown", Value::Null);
        assert_eq!(response_to(client, &id)["result"], Value::Null);
        client.notify("exit", Value::Null);
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

fn document_changes_capabilities() -> Value {
    json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } })
}

fn renamed_edits(client: &mut Client, text: &str, cursor_after: &str, new_name: &str) -> Value {
    client.open(RENAME_URI, 1, text);
    let response = rename(
        client,
        RENAME_URI,
        position_after(text, cursor_after),
        new_name,
    );
    response["result"]["documentChanges"][0]["edits"].clone()
}

#[test]
fn renaming_at_the_declaration_or_at_a_script_read_renames_the_key_and_every_read() {
    with_rename_session(document_changes_capabilities(), |client| {
        client.open(RENAME_URI, 3, OWNER_EXAMPLE);
        let at_key = position_after(OWNER_EXAMPLE, "      HEAD_");
        let at_read = position_after(OWNER_EXAMPLE, "${HEAD_");
        let key_start = OWNER_EXAMPLE.find("HEAD_REF").unwrap();
        assert_eq!(
            prepare_rename(client, RENAME_URI, at_key.clone())["result"],
            json!({
                "range": {
                    "start": utf16_position(OWNER_EXAMPLE, key_start),
                    "end": utf16_position(OWNER_EXAMPLE, key_start + 8)
                },
                "placeholder": "HEAD_REF"
            })
        );
        let read_start = OWNER_EXAMPLE.find("HEAD_REF#").unwrap();
        assert_eq!(
            prepare_rename(client, RENAME_URI, at_read.clone())["result"]["range"]["start"],
            utf16_position(OWNER_EXAMPLE, read_start)
        );
        let expected = versioned_edit(
            RENAME_URI,
            3,
            edits_of_occurrences(OWNER_EXAMPLE, "HEAD_REF", &[0, 1, 2, 3], "SOURCE_BRANCH"),
        );
        assert_eq!(
            rename(client, RENAME_URI, at_key, "SOURCE_BRANCH")["result"],
            expected
        );
        assert_eq!(
            rename(client, RENAME_URI, at_read, "SOURCE_BRANCH")["result"],
            expected
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "      HEAD_", "BRANCH"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[0, 5], "BRANCH"))
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "$HEAD_", "INNER"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[1, 2], "INNER"))
        );
        assert_eq!(
            renamed_edits(client, text, "      HEAD_", "OUTER"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[0, 3], "OUTER"))
        );
    });
}

#[test]
fn a_workflow_variable_renames_inside_the_file_when_a_job_calls_a_reusable_workflow() {
    let callee_uri = "file:///repository/.github/workflows/called.yml";
    let callee = indoc! {r#"
        on: workflow_call
        permissions: {}
        jobs:
          called:
            runs-on: ubuntu-latest
            steps:
              - run: echo "${HEAD_REF:-unset}"
    "#};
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
    with_rename_session(document_changes_capabilities(), |client| {
        client.open(callee_uri, 1, callee);
        client.open(RENAME_URI, 1, text);
        let response = rename(
            client,
            RENAME_URI,
            position_after(text, "  HEAD_"),
            "BRANCH",
        );
        assert_eq!(
            response["result"],
            versioned_edit(
                RENAME_URI,
                1,
                edits_of_occurrences(text, "HEAD_REF", &[0, 1], "BRANCH")
            )
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "      HEAD_", "BRANCH"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[0, 1, 2], "BRANCH"))
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "  HEAD_", "BRANCH"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[0, 1], "BRANCH"))
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "if: env.HEAD", "BRANCH"),
            json!(edits_of_occurrences(
                text,
                "HEAD_REF",
                &[0, 1, 2, 3, 4, 5],
                "BRANCH"
            ))
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "    HEAD_", "IMAGE_REF"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[0, 1], "IMAGE_REF"))
        );
    });
}

#[test]
fn a_composite_action_step_variable_is_renamed_in_its_script() {
    let uri = "file:///repository/actions/setup/action.yml";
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
    with_rename_session(document_changes_capabilities(), |client| {
        client.open(uri, 1, text);
        let response = rename(client, uri, position_after(text, "$HEAD_"), "BRANCH");
        assert_eq!(
            response["result"],
            versioned_edit(
                uri,
                1,
                edits_of_occurrences(text, "HEAD_REF", &[1, 2], "BRANCH")
            )
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_eq!(
            renamed_edits(client, text, "  HEAD_", "BRANCH"),
            json!(edits_of_occurrences(text, "HEAD_REF", &[0], "BRANCH"))
        );
    });
}

#[test]
fn crlf_line_endings_and_wide_characters_give_utf16_positions() {
    let text = concat!(
        "on: push\r\n",
        "permissions: {}\r\n",
        "jobs:\r\n",
        "  test:\r\n",
        "    runs-on: ubuntu-latest\r\n",
        "    env:\r\n",
        "      HEAD_REF: main\r\n",
        "    steps:\r\n",
        "      - run: echo \"é😀 $HEAD_REF\"\r\n",
    );
    with_rename_session(document_changes_capabilities(), |client| {
        let edits = renamed_edits(client, text, "😀 $HEAD", "BRANCH");
        assert_eq!(
            edits,
            json!([
                {
                    "range": {
                        "start": { "line": 6, "character": 6 },
                        "end": { "line": 6, "character": 14 }
                    },
                    "newText": "BRANCH"
                },
                {
                    "range": {
                        "start": { "line": 8, "character": 24 },
                        "end": { "line": 8, "character": 32 }
                    },
                    "newText": "BRANCH"
                }
            ])
        );
        assert_eq!(applied(text, &edits), text.replace("HEAD_REF", "BRANCH"));
    });
}

fn findings_by_line(text: &str) -> Vec<(String, u32)> {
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
        .flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                let origin = diagnostic.origin();
                let line = checked
                    .project
                    .source(origin.source)
                    .and_then(|source| {
                        source.line_column(origin.span.start(), ColumnUnit::Utf8Bytes)
                    })
                    .map_or(0, |position| position.one_based_line);
                (diagnostic.code().as_str().to_owned(), line)
            })
        })
        .collect()
}

#[test]
fn the_renamed_workflow_has_the_findings_of_the_original() {
    let text = formatdoc! {r#"
        {OWNER_EXAMPLE}      - run: echo ${{HEAD_REF}}
    "#};
    with_rename_session(document_changes_capabilities(), |client| {
        let edits = renamed_edits(client, &text, "      HEAD_", "SOURCE_BRANCH");
        let renamed = applied(&text, &edits);
        assert_eq!(renamed, text.replace("HEAD_REF", "SOURCE_BRANCH"));
        let before = findings_by_line(&text);
        assert!(
            before
                .iter()
                .any(|(code, _)| code == "shellcheck-information"),
            "{before:?}"
        );
        assert_eq!(findings_by_line(&renamed), before);
    });
}

#[test]
fn a_client_without_document_changes_receives_changes_by_uri() {
    with_rename_session(json!({}), |client| {
        client.open(RENAME_URI, 1, OWNER_EXAMPLE);
        let response = rename(
            client,
            RENAME_URI,
            position_after(OWNER_EXAMPLE, "      HEAD_"),
            "BRANCH",
        );
        let mut changes = serde_json::Map::new();
        changes.insert(
            RENAME_URI.to_owned(),
            json!(edits_of_occurrences(
                OWNER_EXAMPLE,
                "HEAD_REF",
                &[0, 1, 2, 3],
                "BRANCH"
            )),
        );
        assert_eq!(response["result"], json!({ "changes": changes }));
    });
}

#[test]
fn positions_without_a_variable_documents_that_are_not_open_and_invalid_parameters() {
    with_rename_session(document_changes_capabilities(), |client| {
        client.open(RENAME_URI, 1, OWNER_EXAMPLE);
        assert_eq!(
            prepare_rename(client, RENAME_URI, json!({ "line": 0, "character": 1 }))["result"],
            Value::Null
        );
        let broken = "file:///repository/.github/workflows/broken.yml";
        client.open(broken, 1, "on: [push\n");
        assert_eq!(
            prepare_rename(client, broken, json!({ "line": 0, "character": 1 }))["result"],
            Value::Null
        );
        let closed = "file:///repository/.github/workflows/closed.yml";
        assert_eq!(
            rename(client, closed, json!({ "line": 0, "character": 1 }), "X")["result"],
            Value::Null
        );
        for method in ["textDocument/prepareRename", "textDocument/rename"] {
            let id = client.request(method, json!({ "position": 1 }));
            let response = response_to(client, &id);
            assert_eq!(response["error"]["code"], INVALID_PARAMS);
        }
    });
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

fn assert_refused(client: &mut Client, index: usize, case: &RefusalCase) {
    let text = case.text.as_str();
    let uri = format!("file:///repository/.github/workflows/refusal-{index}.yml");
    client.open(&uri, 1, text);
    let position = position_after(text, case.cursor_after);
    let response = match case.new_name {
        Some(new_name) => rename(client, &uri, position, new_name),
        None => prepare_rename(client, &uri, position),
    };
    assert_eq!(
        response["error"],
        json!({ "code": REQUEST_FAILED, "message": refusal(case) }),
        "case {index}:\n{text}"
    );
}

#[test]
fn each_refusal_names_what_blocks_the_rename() {
    with_rename_session(document_changes_capabilities(), |client| {
        for (index, case) in refusal_cases().iter().enumerate() {
            assert_refused(client, index, case);
        }
    });
}

#[test]
fn shells_of_windows_and_unknown_runners_and_of_composite_steps_refuse_the_rename() {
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
    with_rename_session(document_changes_capabilities(), |client| {
        for (index, case) in cases.iter().enumerate() {
            assert_refused(client, index, case);
        }
        let uri = "file:///repository/actions/setup/action.yml";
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
        client.open(uri, 1, text);
        let response = prepare_rename(client, uri, position_after(text, "    HEAD_"));
        assert_eq!(
            response["error"]["message"],
            formatdoc! {r#"
                the run script on line 8 belongs to a composite action step without a shell

                help: {BY_HAND}"#}
        );
    });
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
    with_rename_session(document_changes_capabilities(), |client| {
        assert_refused(client, 0, &case);
    });
}
