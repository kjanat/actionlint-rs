use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_semantic::Action;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::RemoteFileLocation;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::symbols::NameText;
use actionlint_semantic::symbols::SymbolKind;
use actionlint_semantic::symbols::SymbolTable;
use actionlint_semantic::symbols::SymbolText;
use actionlint_semantic::symbols::UnseenNames;
use actionlint_workflow::model::DocumentKind;
use indoc::indoc;

fn place(project: &Project, location: Location) -> String {
    let source = project.source(location.source).unwrap();
    let line = source
        .line_column(location.span.start(), ColumnUnit::Utf16CodeUnits)
        .unwrap()
        .one_based_line;
    format!("{}:{line}", source.name())
}

fn written(project: &Project, text: &SymbolText) -> String {
    let source = project.source(text.location.source).unwrap();
    match text.name {
        NameText::Verbatim(name) => format!(
            "{} {}",
            place(project, name),
            source.slice(name.span).unwrap()
        ),
        NameText::WrittenOtherwise => format!(
            "{} written as {}",
            place(project, text.location),
            source.slice(text.location.span).unwrap()
        ),
        NameText::WrittenByAScript => {
            format!("{} written by the script", place(project, text.location))
        }
        NameText::AssignedByAScript => {
            format!("{} assigned by the script", place(project, text.location))
        }
        NameText::UsedByAScriptInAnotherForm => format!(
            "{} used by the script as {}",
            place(project, text.location),
            source.slice(text.location.span).unwrap()
        ),
    }
}

fn symbols_of(project: &Project, kind: SymbolKind) -> Vec<String> {
    let table = SymbolTable::of(project);
    let mut symbols: Vec<String> = table
        .symbols()
        .filter(|(_, symbol)| symbol.scope.kind == kind)
        .map(|(id, symbol)| {
            let declarations: Vec<String> = symbol
                .declarations
                .iter()
                .map(|text| written(project, text))
                .collect();
            let mut references: Vec<String> = table
                .references_to(id)
                .map(|reference| written(project, &reference.text))
                .collect();
            references.sort();
            format!(
                "{}: declared at {}; referenced at [{}]",
                symbol.name,
                declarations.join(", "),
                references.join(", ")
            )
        })
        .collect();
    symbols.sort();
    symbols
}

fn unresolved_of(project: &Project, kind: SymbolKind) -> Vec<String> {
    let table = SymbolTable::of(project);
    table
        .references()
        .iter()
        .filter(|reference| reference.scopes[0].kind == kind && !reference.is_resolved())
        .map(|reference| {
            format!(
                "{} at {}",
                reference.name,
                written(project, &reference.text)
            )
        })
        .collect()
}

fn add_workflow(builder: &mut ProjectBuilder, name: &str, text: &str) -> DocumentId {
    builder
        .add_document(
            name,
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap()
}

fn workflow(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    add_workflow(&mut builder, "ci.yml", text);
    builder.build()
}

#[test]
fn a_job_without_references_is_declared_and_needs_resolve_to_jobs_without_case() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          lonely:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          publish:
            needs: [BUILD, release]
            runs-on: ubuntu-latest
            steps:
              - run: echo "${{ needs.build.result }}"
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::Job),
        expected: [
            "build: declared at ci.yml:7 build; referenced at [ci.yml:12 BUILD, ci.yml:15 build]",
            "lonely: declared at ci.yml:3 lonely; referenced at []",
            "publish: declared at ci.yml:11 publish; referenced at []",
        ]
    );
    similar_asserts::assert_eq!(
        actual: unresolved_of(&project, SymbolKind::Job),
        expected: ["release at ci.yml:12 release"]
    );
}

#[test]
fn a_quoted_name_is_spanned_without_its_quotes_and_an_escaped_one_is_written_otherwise() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          publish:
            needs: ["build", "bu\x69ld"]
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::Job),
        expected: [
            r#"build: declared at ci.yml:3 build; referenced at [ci.yml:8 build, ci.yml:8 written as "bu\x69ld"]"#,
            "publish: declared at ci.yml:7 publish; referenced at []",
        ]
    );
}

#[test]
fn a_step_output_belongs_to_the_outputs_of_the_step_and_its_record_name_is_found_in_the_script() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: read
                run: echo "read=1" >> "$GITHUB_OUTPUT"
              - run: echo "${{ steps.read.outputs.read }} ${{ steps.read.outputs.other }}"
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::Step),
        expected: ["read: declared at ci.yml:6 read; referenced at [ci.yml:8 read, ci.yml:8 read]"]
    );
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::StepOutput),
        expected: ["read: declared at ci.yml:7 read; referenced at [ci.yml:8 read]"]
    );
    similar_asserts::assert_eq!(
        actual: unresolved_of(&project, SymbolKind::StepOutput),
        expected: ["other at ci.yml:8 other"]
    );
}

#[test]
fn a_wait_resolves_to_an_earlier_step_with_the_same_case_only() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: prepare
                run: make
                background: true
              - wait: prepare
              - wait: Prepare
              - cancel: later
              - id: later
                run: make
                background: true
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::Step),
        expected: [
            "later: declared at ci.yml:12 later; referenced at []",
            "prepare: declared at ci.yml:6 prepare; referenced at [ci.yml:9 prepare]",
        ]
    );
    similar_asserts::assert_eq!(
        actual: unresolved_of(&project, SymbolKind::Step),
        expected: ["Prepare at ci.yml:10 Prepare", "later at ci.yml:11 later"]
    );
}

#[test]
fn inputs_and_secrets_of_a_called_workflow_are_referenced_by_the_keys_of_each_caller() {
    let mut builder = ProjectBuilder::new();
    let called = add_workflow(
        &mut builder,
        "called.yml",
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  target:
                    type: string
                    required: true
                secrets:
                  token:
                    required: true
            jobs:
              run:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "${{ inputs.target }} ${{ secrets.token }}"
        "#},
    );
    add_workflow(
        &mut builder,
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/called.yml
                with:
                  target: hello
                secrets:
                  token: ${{ secrets.mine }}
              inherited:
                uses: ./.github/workflows/called.yml
                secrets: inherit
        "#},
    );
    for site in builder
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect::<Vec<_>>()
    {
        builder
            .resolve_uses(site, UsesResolution::ReusableWorkflow(called))
            .unwrap();
    }
    let project = builder.build();
    let table = SymbolTable::of(&project);
    similar_asserts::assert_eq!(
        actual: (
            symbols_of(&project, SymbolKind::WorkflowCallInput),
            symbols_of(&project, SymbolKind::WorkflowSecret),
        ),
        expected: (
            vec!["target: declared at called.yml:4 target; referenced at [called.yml:14 target, caller.yml:6 target]".to_owned()],
            vec!["token: declared at called.yml:8 token; referenced at [called.yml:14 token, caller.yml:8 token]".to_owned()],
        )
    );
    let scope_of = |kind| {
        table
            .symbols()
            .find(|(_, symbol)| symbol.scope.kind == kind)
            .unwrap()
            .1
            .scope
    };
    similar_asserts::assert_eq!(
        actual: [
            table.unseen_names(scope_of(SymbolKind::WorkflowCallInput)).is_some(),
            table.unseen_names(scope_of(SymbolKind::WorkflowSecret)).is_some(),
        ],
        expected: [false, true]
    );
}

#[test]
fn a_matrix_key_is_declared_by_axes_and_include_and_referenced_by_exclude_and_expressions() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          test:
            strategy:
              matrix:
                os: [ubuntu-latest]
                include:
                  - os: windows-latest
                    shell: pwsh
                exclude:
                  - os: ubuntu-latest
            runs-on: ${{ matrix.os }}
            steps:
              - run: echo "${{ matrix.shell }}"
          computed:
            strategy:
              matrix: ${{ fromJSON(inputs.matrix) }}
            runs-on: ubuntu-latest
            steps:
              - run: echo "${{ matrix.anything }}"
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::MatrixKey),
        expected: [
            "os: declared at ci.yml:6 os, ci.yml:8 os; referenced at [ci.yml:11 os, ci.yml:12 os]",
            "shell: declared at ci.yml:9 shell; referenced at [ci.yml:14 shell]",
        ]
    );
    let table = SymbolTable::of(&project);
    let computed: Vec<bool> = table
        .references()
        .iter()
        .filter(|reference| reference.name == "anything")
        .map(|reference| table.unseen_names(reference.scopes[0]).is_some())
        .collect();
    similar_asserts::assert_eq!(actual: computed, expected: [true]);
}

#[test]
fn a_step_repeated_through_an_alias_declares_its_id_in_the_scope_of_each_job() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          first:
            runs-on: ubuntu-latest
            steps: &steps
              - id: shared
                run: echo ok
              - run: echo "${{ steps.shared.outcome }}"
          second:
            runs-on: ubuntu-latest
            steps: *steps
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::Step),
        expected: [
            "shared: declared at ci.yml:6 shared; referenced at [ci.yml:8 shared]",
            "shared: declared at ci.yml:6 shared; referenced at [ci.yml:8 shared]",
        ]
    );
}

#[test]
fn two_steps_with_one_id_are_two_declarations_of_one_symbol() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: build
                run: echo one
              - id: build
                run: echo two
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::Step),
        expected: ["build: declared at ci.yml:6 build, ci.yml:8 build; referenced at []"]
    );
}

fn references_on(project: &Project, file: &str, line: u32) -> Vec<String> {
    let table = SymbolTable::of(project);
    let mut found: Vec<String> = table
        .references()
        .iter()
        .filter(|reference| place(project, reference.text.place()) == format!("{file}:{line}"))
        .map(|reference| {
            let targets: Vec<String> = reference
                .targets
                .iter()
                .map(|id| {
                    let symbol = table.symbol(*id);
                    format!(
                        "{:?} at {}",
                        symbol.scope.kind,
                        place(project, symbol.declarations[0].location)
                    )
                })
                .collect();
            if targets.is_empty() {
                format!("{} unresolved", reference.name)
            } else {
                format!("{} -> {}", reference.name, targets.join(" and "))
            }
        })
        .collect();
    found.sort();
    found
}

fn runtime_causes(project: &Project, kind: SymbolKind) -> Vec<String> {
    let table = SymbolTable::of(project);
    let mut scopes: Vec<_> = table
        .symbols()
        .map(|(_, symbol)| symbol.scope)
        .chain(
            table
                .references()
                .iter()
                .flat_map(|reference| reference.scopes.clone()),
        )
        .filter(|scope| scope.kind == kind)
        .collect();
    scopes.sort();
    scopes.dedup();
    scopes
        .into_iter()
        .filter_map(|scope| table.unseen_names(scope))
        .map(|names| match names {
            UnseenNames::DecidedAtRunTime(cause)
            | UnseenNames::InAnUnreadScript(cause)
            | UnseenNames::InActionCode(cause) => place(project, cause),
        })
        .collect()
}

enum Callee<'text> {
    Workflow(&'text str),
    LocalAction(&'text str),
    RemoteAction(&'text str),
}

fn with_callee(caller: &str, callee: Callee<'_>) -> Project {
    let mut builder = ProjectBuilder::new();
    add_workflow(&mut builder, "ci.yml", caller);
    let resolution = match callee {
        Callee::Workflow(text) => {
            UsesResolution::ReusableWorkflow(add_workflow(&mut builder, "called.yml", text))
        }
        Callee::LocalAction(text) | Callee::RemoteAction(text) => {
            let manifest = match callee {
                Callee::RemoteAction(_) => builder
                    .add_remote_document(
                        &RemoteFileLocation {
                            path: "foo/action.yml".to_owned(),
                            revision: RemoteRevision {
                                repository: RemoteRepository {
                                    host: RemoteRepositoryHost::GitHubDotCom,
                                    owner: "org".to_owned(),
                                    name: "project".to_owned(),
                                },
                                git_ref: "dev".to_owned(),
                            },
                        },
                        text,
                        DocumentKind::ActionManifest,
                        DocumentRole::ActionManifestByFileName,
                    )
                    .unwrap(),
                Callee::Workflow(_) | Callee::LocalAction(_) => builder
                    .add_document(
                        "foo/action.yml",
                        text,
                        DocumentKind::ActionManifest,
                        DocumentRole::ActionManifestByFileName,
                    )
                    .unwrap(),
            };
            UsesResolution::Action(
                builder
                    .add_action(Action {
                        identity: ActionIdentity::DirectoryInProject {
                            path: "foo".to_owned(),
                        },
                        declaration: ActionDeclaration::ManifestFile { manifest },
                    })
                    .unwrap(),
            )
        }
    };
    for site in builder
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect::<Vec<_>>()
    {
        builder.resolve_uses(site, resolution).unwrap();
    }
    builder.build()
}

#[test]
fn needs_resolves_only_the_jobs_that_the_job_needs_directly() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            outputs:
              version: v1
            steps:
              - run: echo ok
          middle:
            needs: "build"
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ needs.build.outputs.version }}
          deploy:
            needs: middle
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ needs.build.outputs.version }}
    "#});
    similar_asserts::assert_eq!(
        actual: [references_on(&project, "ci.yml", 13), references_on(&project, "ci.yml", 18)],
        expected: [
            vec!["build -> Job at ci.yml:3".to_owned(), "version -> JobOutput at ci.yml:6".to_owned()],
            vec!["build unresolved".to_owned()],
        ]
    );
}

#[test]
fn a_context_that_is_unavailable_where_it_is_written_has_no_references() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          a:
            runs-on: ubuntu-latest
            if: steps.compile.outcome == 'success'
            outputs:
              valid: ${{ steps.compile.outcome }}
            steps:
              - id: compile
                run: echo "${{ jobs.a.result }}"
    "#});
    similar_asserts::assert_eq!(
        actual: [
            references_on(&project, "ci.yml", 5),
            references_on(&project, "ci.yml", 7),
            references_on(&project, "ci.yml", 10),
        ],
        expected: [vec![], vec!["compile -> Step at ci.yml:9".to_owned()], vec![]]
    );
}

#[test]
fn a_caller_passes_call_inputs_and_github_event_inputs_reads_dispatch_inputs() {
    let project = with_callee(
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/called.yml
                with:
                  target: hello
                  other: proxy
        "#},
        Callee::Workflow(indoc! {r#"
            on:
              workflow_call:
                inputs:
                  target:
                    type: string
                  both:
                    type: string
              workflow_dispatch:
                inputs:
                  other:
                    type: string
                  both:
                    type: string
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "${{ inputs.target }} ${{ github.event.inputs.target }} ${{ github.event.inputs.other }} ${{ inputs.both }}"
        "#}),
    );
    similar_asserts::assert_eq!(
        actual: [
            references_on(&project, "ci.yml", 6),
            references_on(&project, "ci.yml", 7),
            references_on(&project, "called.yml", 18),
        ],
        expected: [
            vec!["target -> WorkflowCallInput at called.yml:4".to_owned()],
            vec!["other unresolved".to_owned()],
            vec![
                "both -> WorkflowCallInput at called.yml:6 and WorkflowDispatchInput at called.yml:12".to_owned(),
                "other -> WorkflowDispatchInput at called.yml:10".to_owned(),
                "target -> WorkflowCallInput at called.yml:4".to_owned(),
                "target unresolved".to_owned(),
            ],
        ]
    );
}

#[test]
fn an_implicit_condition_gives_one_reference_per_name() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: make
          test:
            needs: build
            if: needs.build.result == 'success'
            runs-on: ubuntu-latest
            steps:
              - if: ${{ needs.build.result == 'success' }}
                run: echo ok
    "#});
    similar_asserts::assert_eq!(
        actual: [references_on(&project, "ci.yml", 9), references_on(&project, "ci.yml", 12)],
        expected: [
            vec!["build -> Job at ci.yml:3".to_owned()],
            vec!["build -> Job at ci.yml:3".to_owned()],
        ]
    );
}

#[test]
fn a_remote_manifest_holds_references_like_a_local_one() {
    let caller = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: setup
                uses: ./foo
                with:
                  tag: v1
              - run: echo ${{ steps.setup.outputs.ver }}
    "#};
    let manifest = indoc! {r#"
        name: action
        description: foo
        inputs:
          tag:
            description: tag
        outputs:
          ver:
            description: v
            value: ${{ steps.read.outputs.ver }}
        runs:
          using: composite
          steps:
            - id: read
              shell: bash
              run: |
                echo "${{ inputs.tag }}"
                echo 'ver=one' >> "$GITHUB_OUTPUT"
    "#};
    let inside = |project: &Project, file: &str| {
        [9, 16]
            .into_iter()
            .flat_map(|line| references_on(project, file, line))
            .collect::<Vec<_>>()
    };
    let local = with_callee(caller, Callee::LocalAction(manifest));
    let remote = with_callee(caller, Callee::RemoteAction(manifest));
    similar_asserts::assert_eq!(
        actual: [
            inside(&local, "foo/action.yml"),
            inside(&remote, "github.com/org/project/foo/action.yml@dev"),
            references_on(&remote, "ci.yml", 9),
            references_on(&remote, "ci.yml", 10),
        ],
        expected: [
            vec![
                "read -> Step at foo/action.yml:13".to_owned(),
                "ver -> StepOutput at foo/action.yml:17".to_owned(),
                "tag -> ActionInput at foo/action.yml:4".to_owned(),
            ],
            vec![
                "read -> Step at github.com/org/project/foo/action.yml@dev:13".to_owned(),
                "ver -> StepOutput at github.com/org/project/foo/action.yml@dev:17".to_owned(),
                "tag -> ActionInput at github.com/org/project/foo/action.yml@dev:4".to_owned(),
            ],
            vec!["tag -> ActionInput at github.com/org/project/foo/action.yml@dev:4".to_owned()],
            vec![
                "setup -> Step at ci.yml:6".to_owned(),
                "ver -> ActionOutput at github.com/org/project/foo/action.yml@dev:7".to_owned(),
            ],
        ]
    );
}

#[test]
fn the_keys_and_outputs_of_an_unresolved_callee_are_unresolved_references_in_a_scope_of_names_known_at_run_time()
 {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          call:
            uses: ./.github/workflows/missing.yml
            with:
              stage: prod
            secrets:
              token: ${{ secrets.MINE }}
          consumer:
            needs: call
            runs-on: ubuntu-latest
            steps:
              - id: external
                uses: third/party@ref
                with:
                  source: file
              - run: echo ${{ needs.call.outputs.VERSION }} ${{ steps.external.outputs.FILE }}
    "#});
    similar_asserts::assert_eq!(
        actual: (
            [6, 8, 16, 17]
                .into_iter()
                .flat_map(|line| references_on(&project, "ci.yml", line))
                .collect::<Vec<_>>(),
            [
                runtime_causes(&project, SymbolKind::WorkflowCallInput),
                runtime_causes(&project, SymbolKind::WorkflowSecret),
                runtime_causes(&project, SymbolKind::WorkflowOutput),
                runtime_causes(&project, SymbolKind::ActionInput),
                runtime_causes(&project, SymbolKind::ActionOutput),
            ],
        ),
        expected: (
            vec![
                "stage unresolved".to_owned(),
                "MINE unresolved".to_owned(),
                "token unresolved".to_owned(),
                "source unresolved".to_owned(),
                "FILE unresolved".to_owned(),
                "VERSION unresolved".to_owned(),
                "call -> Job at ci.yml:3".to_owned(),
                "external -> Step at ci.yml:13".to_owned(),
            ],
            [
                vec!["ci.yml:4".to_owned()],
                vec!["ci.yml:4".to_owned()],
                vec!["ci.yml:4".to_owned()],
                vec!["ci.yml:14".to_owned()],
                vec!["ci.yml:14".to_owned()],
            ],
        )
    );
}

#[test]
fn an_output_read_through_a_computed_or_filtered_owner_makes_the_outputs_known_at_run_time() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            outputs:
              version: hello
            steps:
              - id: read
                run: echo 'version=one' >> "$GITHUB_OUTPUT"
              - run: echo ${{ toJSON(steps.*.outputs.version) }}
          deploy:
            needs: build
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ needs[format('{0}', 'build')].outputs.version }}
    "#});
    similar_asserts::assert_eq!(
        actual: [
            runtime_causes(&project, SymbolKind::JobOutput),
            runtime_causes(&project, SymbolKind::StepOutput),
        ],
        expected: [vec!["ci.yml:15".to_owned()], vec!["ci.yml:10".to_owned()]]
    );
}

#[test]
fn each_record_name_that_a_script_writes_is_found_in_the_script() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: read
                run: |
                  echo 'version=one' >> "$GITHUB_OUTPUT"
                  echo 'first=hello
                  second=world' >> "$GITHUB_OUTPUT"
                  echo "cou""nt=3" >> "$GITHUB_OUTPUT"
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::StepOutput),
        expected: [
            "count: declared at ci.yml:11 written by the script; referenced at []",
            "first: declared at ci.yml:9 first; referenced at []",
            "second: declared at ci.yml:10 second; referenced at []",
            "version: declared at ci.yml:8 version; referenced at []",
        ]
    );
}

#[test]
fn an_environment_variable_resolves_to_the_innermost_env_that_is_visible() {
    let project = workflow(indoc! {r#"
        on: push
        env:
          BUILD: workflow
        jobs:
          publish:
            runs-on: ubuntu-latest
            env:
              BUILD: job
            steps:
              - id: deploy
                env:
                  BUILD: step
                  COPIED: ${{ env.BUILD }}
                run: |
                  echo "${{ env.build }} $BUILD $build"
                  echo "reported=done" >> "$GITHUB_ENV"
              - run: echo "${{ env.BUILD }} ${{ env.reported }} $reported"
    "#});
    similar_asserts::assert_eq!(
        actual: [13, 15, 17].map(|line| references_on(&project, "ci.yml", line)),
        expected: [
            vec!["BUILD -> EnvironmentVariable at ci.yml:8".to_owned()],
            vec![
                "BUILD -> EnvironmentVariable at ci.yml:12".to_owned(),
                "build -> EnvironmentVariable at ci.yml:12".to_owned(),
                "build unresolved".to_owned(),
            ],
            vec![
                "BUILD -> EnvironmentVariable at ci.yml:8".to_owned(),
                "reported -> EnvironmentVariable at ci.yml:16".to_owned(),
                "reported -> EnvironmentVariable at ci.yml:16".to_owned(),
            ],
        ]
    );
}

#[test]
fn a_service_container_and_a_workflow_name_are_declared_and_referenced() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "build.yml",
        indoc! {r#"
            name: Build
            on: push
            jobs:
              serve:
                runs-on: ubuntu-latest
                services:
                  db:
                    image: postgres
                steps:
                  - run: echo "${{ job.services.db.id }} ${{ job.services.cache.id }}"
        "#},
    );
    add_workflow(
        &mut builder,
        "report.yml",
        indoc! {r#"
            on:
              workflow_run:
                workflows: [Build, "Bu*", Missing]
            jobs:
              report:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ok
        "#},
    );
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: [
            references_on(&project, "build.yml", 10),
            references_on(&project, "report.yml", 3),
        ],
        expected: [
            vec![
                "cache unresolved".to_owned(),
                "db -> ServiceContainer at build.yml:7".to_owned(),
            ],
            vec![
                "Bu* -> WorkflowName at build.yml:1".to_owned(),
                "Build -> WorkflowName at build.yml:1".to_owned(),
                "Missing unresolved".to_owned(),
            ],
        ]
    );
}

#[test]
fn workflow_names_in_another_case_are_two_symbols() {
    let mut builder = ProjectBuilder::new();
    for (file, name) in [("upper.yml", "Build"), ("lower.yml", "build")] {
        add_workflow(
            &mut builder,
            file,
            &format!(
                "name: {name}\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n"
            ),
        );
    }
    add_workflow(
        &mut builder,
        "report.yml",
        indoc! {r#"
            on:
              workflow_run:
                workflows: [build]
            jobs:
              report:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ok
        "#},
    );
    similar_asserts::assert_eq!(
        actual: symbols_of(&builder.build(), SymbolKind::WorkflowName),
        expected: [
            "Build: declared at upper.yml:1 Build; referenced at []",
            "build: declared at lower.yml:1 build; referenced at [report.yml:3 build]",
        ]
    );
}

#[test]
fn the_inputs_and_outputs_of_an_action_with_code_are_unseen_names() {
    let caller = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: ./foo
                with:
                  version: 1
    "#};
    let manifest = |runs: &str| {
        format!(
            "name: action\ndescription: foo\ninputs:\n  version:\n    description: v\noutputs:\n  path:\n    description: p\nruns:\n{runs}"
        )
    };
    let unseen = |runs: &str| {
        let project = with_callee(caller, Callee::LocalAction(&manifest(runs)));
        let table = SymbolTable::of(&project);
        [SymbolKind::ActionInput, SymbolKind::ActionOutput].map(|kind| {
            table
                .symbols()
                .find(|(_, symbol)| symbol.scope.kind == kind)
                .and_then(|(_, symbol)| table.unseen_names(symbol.scope))
                .map(|names| match names {
                    UnseenNames::DecidedAtRunTime(cause) => {
                        format!("run time at {}", place(&project, cause))
                    }
                    UnseenNames::InAnUnreadScript(cause) => {
                        format!("unread script at {}", place(&project, cause))
                    }
                    UnseenNames::InActionCode(cause) => {
                        format!("action code at {}", place(&project, cause))
                    }
                })
        })
    };
    similar_asserts::assert_eq!(
        actual: [
            unseen("  using: node24\n  main: index.js\n"),
            unseen("  using: docker\n  image: Dockerfile\n"),
            unseen("  using: composite\n  steps: []\n"),
        ],
        expected: [
            [
                Some("action code at foo/action.yml:10".to_owned()),
                Some("action code at foo/action.yml:10".to_owned()),
            ],
            [
                Some("action code at foo/action.yml:10".to_owned()),
                Some("action code at foo/action.yml:10".to_owned()),
            ],
            [None, None],
        ]
    );
}

#[test]
fn outputs_read_through_a_computed_or_whole_container_are_known_at_run_time() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            outputs:
              version: hello
            steps:
              - id: read
                run: echo 'version=one' >> "$GITHUB_OUTPUT"
              - run: echo ${{ toJSON(steps.read) }}
          deploy:
            needs: build
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ needs.build[format('{0}', 'outputs')].version }}
    "#});
    similar_asserts::assert_eq!(
        actual: [
            runtime_causes(&project, SymbolKind::JobOutput),
            runtime_causes(&project, SymbolKind::StepOutput),
        ],
        expected: [vec!["ci.yml:15".to_owned()], vec!["ci.yml:10".to_owned()]]
    );
}

#[test]
fn inherited_secrets_and_a_whole_or_computed_context_make_their_names_known_at_run_time() {
    let project = with_callee(
        indoc! {r#"
            on:
              workflow_call:
                secrets:
                  TOKEN:
                    required: true
              workflow_dispatch:
                inputs:
                  stage:
                    type: string
            jobs:
              call:
                uses: ./.github/workflows/called.yml
                secrets: inherit
              show:
                runs-on: ubuntu-latest
                services:
                  db:
                    image: postgres
                steps:
                  - run: echo ${{ github.event[format('{0}', 'inputs')].stage }} ${{ toJSON(job.services) }}
        "#},
        Callee::Workflow(indoc! {r#"
            on:
              workflow_call:
                secrets:
                  TOKEN:
                    required: true
            jobs:
              use:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ok
        "#}),
    );
    similar_asserts::assert_eq!(
        actual: [
            runtime_causes(&project, SymbolKind::WorkflowSecret),
            runtime_causes(&project, SymbolKind::WorkflowDispatchInput),
            runtime_causes(&project, SymbolKind::ServiceContainer),
        ],
        expected: [
            vec!["ci.yml:13".to_owned(), "ci.yml:13".to_owned()],
            vec!["ci.yml:20".to_owned()],
            vec!["ci.yml:20".to_owned()],
        ]
    );
}

#[test]
fn environment_variables_in_another_case_are_two_symbols() {
    let project = workflow(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: |
                  echo "FOO=one" >> "$GITHUB_ENV"
                  echo "foo=two" >> "$GITHUB_ENV"
              - run: echo "$foo ${{ env.FOO }}"
    "#});
    similar_asserts::assert_eq!(
        actual: symbols_of(&project, SymbolKind::EnvironmentVariable),
        expected: [
            "FOO: declared at ci.yml:7 FOO; referenced at [ci.yml:9 FOO]",
            "foo: declared at ci.yml:8 foo; referenced at [ci.yml:9 foo]",
        ]
    );
}
