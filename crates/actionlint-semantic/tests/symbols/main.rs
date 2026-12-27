use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::symbols::NameText;
use actionlint_semantic::symbols::ReferenceTarget;
use actionlint_semantic::symbols::SymbolKind;
use actionlint_semantic::symbols::SymbolTable;
use actionlint_semantic::symbols::SymbolText;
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
        .filter(|reference| {
            reference.scope.kind == kind && reference.target == ReferenceTarget::Unresolved
        })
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
fn a_step_output_belongs_to_the_outputs_of_the_step_and_its_record_is_written_by_the_script() {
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
        expected: ["read: declared at ci.yml:7 written by the script; referenced at [ci.yml:8 read]"]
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
            symbols_of(&project, SymbolKind::WorkflowInput),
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
            table.has_names_known_at_run_time(scope_of(SymbolKind::WorkflowInput)),
            table.has_names_known_at_run_time(scope_of(SymbolKind::WorkflowSecret)),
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
        .map(|reference| table.has_names_known_at_run_time(reference.scope))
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
