use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::mem::discriminant;

use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::rules::invalid_identifier_wording;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::DocumentProblems;
use actionlint_semantic::Project;
use actionlint_semantic::symbols::IncompleteAnalysis;
use actionlint_semantic::symbols::NameConflict;
use actionlint_semantic::symbols::NameText;
use actionlint_semantic::symbols::ResolutionCondition;
use actionlint_semantic::symbols::ResolutionOutcome;
use actionlint_semantic::symbols::ScopeOwner;
use actionlint_semantic::symbols::SymbolId;
use actionlint_semantic::symbols::SymbolKind;
use actionlint_semantic::symbols::SymbolReference;
use actionlint_semantic::symbols::SymbolTable;
use actionlint_semantic::symbols::SymbolText;
use actionlint_workflow::model_queries::RunnerPlatform;
use indoc::formatdoc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameTarget {
    pub name: String,
    pub location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub target: RenameTarget,
    pub fix: Fix,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRefusal {
    wording: DiagnosticWording,
}

impl RenameRefusal {
    pub fn statement(&self) -> &str {
        self.wording.statement()
    }

    pub fn help(&self) -> Option<&str> {
        self.wording.help()
    }

    pub fn message(&self) -> String {
        let statement = self.statement();
        match self.help() {
            Some(help) => formatdoc! {r#"
                {statement}

                help: {help}"#},
            None => statement.to_owned(),
        }
    }
}

impl From<DiagnosticWording> for RenameRefusal {
    fn from(wording: DiagnosticWording) -> Self {
        Self { wording }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedFile<'source> {
    pub name: &'source str,
    pub original: &'source str,
    pub text: String,
}

fn stating(statement: String) -> RenameRefusal {
    DiagnosticWording::stating(statement).into()
}

fn stating_with_help(statement: String, help: String) -> RenameRefusal {
    DiagnosticWording::stating(statement).with_help(help).into()
}

fn line_of(project: &Project, location: Location) -> u32 {
    project
        .source(location.source)
        .and_then(|source| source.line_column(location.span.start(), ColumnUnit::Utf16CodeUnits))
        .map_or(0, |position| position.one_based_line)
}

fn file_of(project: &Project, source: SourceId) -> String {
    project
        .source(source)
        .map_or_else(String::new, |source| source.name().to_owned())
}

fn source_text_at(project: &Project, location: Location) -> String {
    project
        .source(location.source)
        .and_then(|source| source.slice(location.span))
        .map_or_else(String::new, str::to_owned)
}

fn kind_of(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::WorkflowName => "workflow name",
        SymbolKind::Job => "job id",
        SymbolKind::Step => "step id",
        SymbolKind::JobOutput => "job output",
        SymbolKind::StepOutput => "step output",
        SymbolKind::WorkflowCallInput => "workflow_call input",
        SymbolKind::WorkflowDispatchInput => "workflow_dispatch input",
        SymbolKind::WorkflowSecret => "workflow secret",
        SymbolKind::WorkflowOutput => "workflow output",
        SymbolKind::ActionInput => "action input",
        SymbolKind::ActionOutput => "action output",
        SymbolKind::MatrixKey => "matrix key",
        SymbolKind::ServiceContainer => "service container",
        SymbolKind::EnvironmentVariable => "environment variable",
    }
}

fn collect_linked_symbols(table: &SymbolTable, first: Vec<SymbolId>) -> BTreeSet<SymbolId> {
    let mut found: BTreeSet<SymbolId> = BTreeSet::new();
    let mut unread = first;
    while let Some(id) = unread.pop() {
        if !found.insert(id) {
            continue;
        }
        for reference in table.references_to(id) {
            for resolution in &reference.resolutions {
                let ResolutionOutcome::Declarations(ids) = &resolution.outcome else {
                    continue;
                };
                if ids.contains(&id) {
                    unread.extend(ids.iter().filter(|other| !found.contains(other)));
                }
            }
        }
    }
    found
}

fn texts_of<'table>(
    table: &'table SymbolTable,
    symbols: &BTreeSet<SymbolId>,
) -> Vec<&'table SymbolText> {
    symbols
        .iter()
        .flat_map(|id| {
            table
                .symbol(*id)
                .declarations
                .iter()
                .chain(table.references_to(*id).map(|reference| &reference.text))
        })
        .collect()
}

fn incomplete_analysis_refusal(
    project: &Project,
    analysis: &IncompleteAnalysis,
    kind: SymbolKind,
) -> RenameRefusal {
    let location = analysis.location();
    let line = line_of(project, location);
    let file = file_of(project, location.source);
    match analysis {
        IncompleteAnalysis::Expression { .. }
        | IncompleteAnalysis::ScriptWritesUnknownText { .. } => stating_with_help(
            format!(
                "line {line} of \"{file}\" decides {}s when the workflow runs",
                kind_of(kind)
            ),
            format!("write each name on line {line} in the YAML, then rename again"),
        ),
        IncompleteAnalysis::ScriptWithoutReader { .. }
        | IncompleteAnalysis::UnlistedEnvironmentRead { .. } => stating(format!(
            "the rename can't read the script on line {line} of \"{file}\""
        )),
        IncompleteAnalysis::ActionCode { .. } => stating(format!(
            "the rename can't read the action code on line {line} of \"{file}\""
        )),
        IncompleteAnalysis::UnresolvedCallee { .. } => stating(format!(
            "the rename can't read the action or workflow on line {line} of \"{file}\""
        )),
        IncompleteAnalysis::UnknownCaller { .. } => stating(format!(
            "the caller of this action on line {line} of {file} may supply environment variables"
        )),
        IncompleteAnalysis::InheritedSecrets { .. } => stating_with_help(
            format!("line {line} of \"{file}\" passes every secret to the called workflow"),
            format!("list the secrets on line {line}, then rename again"),
        ),
    }
}

fn circumstance_of(project: &Project, conditions: &[ResolutionCondition]) -> String {
    conditions
        .iter()
        .map(|condition| match condition {
            ResolutionCondition::Runner(RunnerPlatform::Windows) => {
                " on a Windows runner".to_owned()
            }
            ResolutionCondition::Runner(
                RunnerPlatform::MacOsOrLinux | RunnerPlatform::Undetermined(_),
            ) => " on a Linux or macOS runner".to_owned(),
            ResolutionCondition::StepRuns(step) => {
                format!(" when the step on line {} runs", line_of(project, *step))
            }
            ResolutionCondition::StepIsSkipped(step) => {
                format!(
                    " when the step on line {} is skipped",
                    line_of(project, *step)
                )
            }
            ResolutionCondition::ScriptWrites(at) => format!(
                " when the script on line {} writes the variable",
                line_of(project, *at)
            ),
            ResolutionCondition::ScriptDoesNotWrite(at) => format!(
                " when the script on line {} leaves the variable unchanged",
                line_of(project, *at)
            ),
            ResolutionCondition::UnlessAll(conditions) => format!(
                " unless all of these conditions hold{}",
                circumstance_of(project, conditions)
            ),
            ResolutionCondition::CalledFrom(call) => format!(
                " when line {} of \"{}\" calls it",
                line_of(project, *call),
                file_of(project, call.source)
            ),
        })
        .collect()
}

fn resolutions_stay_within(
    project: &Project,
    table: &SymbolTable,
    reference: &SymbolReference,
    symbols: &BTreeSet<SymbolId>,
    kind: SymbolKind,
) -> Result<(), RenameRefusal> {
    let reading = format!(
        "line {} of \"{}\"",
        line_of(project, reference.text.location),
        file_of(project, reference.text.location.source)
    );
    for resolution in &reference.resolutions {
        let circumstance = circumstance_of(
            project,
            &resolution.conditions.iter().cloned().collect::<Vec<_>>(),
        );
        match &resolution.outcome {
            ResolutionOutcome::Declarations(ids) if ids.iter().all(|id| symbols.contains(id)) => {}
            ResolutionOutcome::Declarations(ids) => {
                let other = ids
                    .iter()
                    .find(|id| !symbols.contains(id))
                    .map(|id| table.symbol(*id).declarations[0].location);
                let from = other.map_or_else(String::new, |location| {
                    format!(
                        " from line {} of \"{}\"",
                        line_of(project, location),
                        file_of(project, location.source)
                    )
                });
                return Err(stating(format!(
                    "{reading} reads \"{}\"{from}{circumstance}",
                    reference.name
                )));
            }
            ResolutionOutcome::Unresolved => {
                return Err(stating(format!(
                    "{reading} finds no \"{}\"{circumstance}",
                    reference.name
                )));
            }
            ResolutionOutcome::Incomplete { analyses, .. } => {
                return Err(incomplete_analysis_refusal(
                    project,
                    analyses.earliest(),
                    kind,
                ));
            }
        }
    }
    Ok(())
}

fn editable(
    project: &Project,
    table: &SymbolTable,
    symbols: &BTreeSet<SymbolId>,
) -> Result<(), RenameRefusal> {
    for id in symbols {
        let symbol = table.symbol(*id);
        if symbol.scope.kind == SymbolKind::Step && symbol.declarations.len() > 1 {
            let lines: Vec<String> = symbol
                .declarations
                .iter()
                .map(|text| line_of(project, text.location).to_string())
                .collect();
            return Err(stating_with_help(
                format!(
                    "lines {} declare the step id \"{}\"",
                    lines.join(" and "),
                    symbol.name
                ),
                "give each step its own id, then rename again".to_owned(),
            ));
        }
        if let Some(analyses) = table.unknown_declarations_in(symbol.scope) {
            return Err(incomplete_analysis_refusal(
                project,
                analyses.earliest(),
                symbol.scope.kind,
            ));
        }
        if let Some(unknown) = table
            .unknown_references()
            .iter()
            .find(|unknown| unknown.may_read.contains(id))
        {
            return Err(incomplete_analysis_refusal(
                project,
                &unknown.analysis,
                symbol.scope.kind,
            ));
        }
        for reference in table.references_to(*id) {
            resolutions_stay_within(project, table, reference, symbols, symbol.scope.kind)?;
        }
    }
    let first_name = symbols
        .first()
        .map(|id| table.symbol(*id).name.clone())
        .unwrap_or_default();
    for text in texts_of(table, symbols) {
        let file = file_of(project, text.location.source);
        let outside = project
            .documents()
            .iter()
            .find(|document| document.source().id() == text.location.source)
            .is_none_or(|document| document.origin() != DocumentOrigin::ProjectFile);
        if outside {
            return Err(stating_with_help(
                format!("\"{first_name}\" comes from \"{file}\", outside this workspace"),
                format!("rename \"{first_name}\" in the repository of \"{file}\" first"),
            ));
        }
        let line = line_of(project, text.location);
        match text.name {
            NameText::Verbatim(_) => {}
            NameText::WrittenOtherwise => {
                return Err(stating_with_help(
                    format!(
                        "line {line} writes \"{first_name}\" as {}",
                        source_text_at(project, text.location)
                    ),
                    "write it without quotes or escapes, then rename again".to_owned(),
                ));
            }
            NameText::WrittenByAScript => {
                return Err(stating_with_help(
                    format!("the rename can't find \"{first_name}\" in the script on line {line}"),
                    format!("write {first_name}=... once in the script, then rename again"),
                ));
            }
            NameText::AssignedByAScript => {
                return Err(stating_with_help(
                    format!("line {line} assigns \"{first_name}\" in the script"),
                    "give the script variable its own name, then rename again".to_owned(),
                ));
            }
            NameText::UsedByAScriptInAnotherForm => {
                return Err(stating(format!(
                    "the rename can't edit the use of \"{first_name}\" on line {line}"
                )));
            }
        }
    }
    Ok(())
}

fn target_at(
    project: &Project,
    table: &SymbolTable,
    source: SourceId,
    cursor: ByteOffset,
) -> Option<(BTreeSet<SymbolId>, RenameTarget)> {
    let at_cursor = table.symbols_at(source, cursor);
    let first = *at_cursor.first()?;
    let symbols = collect_linked_symbols(table, at_cursor);
    let holds = |text: &SymbolText| {
        let place = text.place();
        place.source == source && place.span.start() <= cursor && cursor <= place.span.end()
    };
    let symbol = table.symbol(first);
    let location = symbol
        .declarations
        .iter()
        .chain(table.references_to(first).map(|reference| &reference.text))
        .find(|text| holds(text))
        .map_or_else(|| symbol.declarations[0].place(), SymbolText::place);
    Some((
        symbols,
        RenameTarget {
            name: source_text_at(project, location),
            location,
        },
    ))
}

pub fn rename_target_at(
    project: &Project,
    source: SourceId,
    cursor: ByteOffset,
) -> Result<Option<RenameTarget>, RenameRefusal> {
    let table = SymbolTable::of(project);
    let Some((symbols, target)) = target_at(project, &table, source, cursor) else {
        return Ok(None);
    };
    editable(project, &table, &symbols)?;
    Ok(Some(target))
}

pub fn rename_at(
    project: &Project,
    source: SourceId,
    cursor: ByteOffset,
    new_name: &str,
    reread: &dyn Fn(&[RenamedFile<'_>]) -> Result<Project, String>,
) -> Result<Option<Rename>, RenameRefusal> {
    let table = SymbolTable::of(project);
    let Some((symbols, target)) = target_at(project, &table, source, cursor) else {
        return Ok(None);
    };
    editable(project, &table, &symbols)?;
    let kind = symbols.first().map(|id| table.symbol(*id).scope.kind);
    if kind == Some(SymbolKind::WorkflowName) {
        if new_name.is_empty() {
            return Err(stating("the new workflow name is empty".to_owned()));
        }
        if new_name.contains(['\n', '\r']) {
            return Err(stating(
                "the new workflow name holds a line break".to_owned(),
            ));
        }
    } else if let Some(wording) = invalid_identifier_wording("the new", new_name) {
        return Err(wording.into());
    }
    for &id in &symbols {
        if let Some(conflict) = table.name_conflicts(id, &symbols, new_name).first() {
            return Err(stating(match conflict {
                NameConflict::Declaration { symbol, conditions } => format!(
                    "line {} already declares the {} \"{}\"{}",
                    line_of(project, symbol.declarations[0].location),
                    kind_of(symbol.scope.kind),
                    symbol.name,
                    circumstance_of(project, conditions)
                ),
                NameConflict::Reference(reference) => format!(
                    "line {} of \"{}\" already refers to \"{}\"",
                    line_of(project, reference.text.location),
                    file_of(project, reference.text.location.source),
                    reference.name
                ),
            }));
        }
    }
    let mut edits: Vec<TextEdit> = texts_of(&table, &symbols)
        .iter()
        .map(|text| edit_of(text, new_name))
        .collect();
    edits.sort_unstable_by_key(|edit| edit.location);
    edits.dedup();
    let fix = Fix::new(
        format!("Rename \"{}\" to \"{new_name}\"", target.name),
        FixApplicability::NeedsReview,
        edits,
    )
    .map_err(|problem| stating(problem.to_string()))?;
    let shifts = OffsetShifts::of(project, fix.edits());
    let mut renamed_files = Vec::new();
    for (source, edits) in &shifts.edits {
        let Some(text) = project.source(*source) else {
            continue;
        };
        renamed_files.push(RenamedFile {
            name: text.name(),
            original: text.text(),
            text: apply_text_edits(text.text(), edits)
                .map_err(|problem| stating(problem.to_string()))?,
        });
    }
    let renamed = reread(&renamed_files).map_err(stating)?;
    if let Some(change) = first_change(project, &table, &symbols, &shifts, &renamed, new_name) {
        return Err(stating(change));
    }
    Ok(Some(Rename { target, fix }))
}

struct OffsetShifts {
    edits: BTreeMap<SourceId, Vec<TextEdit>>,
    ends_and_growth: BTreeMap<SourceId, Vec<(u32, i64)>>,
    names: HashMap<SourceId, String>,
}

impl OffsetShifts {
    fn of(project: &Project, edits: &[TextEdit]) -> Self {
        let mut by_source: BTreeMap<SourceId, Vec<TextEdit>> = BTreeMap::new();
        for edit in edits {
            by_source
                .entry(edit.location.source)
                .or_default()
                .push(edit.clone());
        }
        let ends_and_growth = by_source
            .iter()
            .map(|(source, edits)| {
                let mut growth = 0;
                let shifts = edits
                    .iter()
                    .map(|edit| {
                        growth += i64::try_from(edit.replacement.len()).unwrap_or(i64::MAX)
                            - i64::from(edit.location.span.len());
                        (edit.location.span.end().to_u32(), growth)
                    })
                    .collect();
                (*source, shifts)
            })
            .collect();
        let names = project
            .documents()
            .iter()
            .map(|document| (document.source().id(), document.source().name().to_owned()))
            .collect();
        Self {
            edits: by_source,
            ends_and_growth,
            names,
        }
    }

    fn after(&self, location: Location) -> Place {
        let offset = location.span.start().to_u32();
        let growth = self
            .ends_and_growth
            .get(&location.source)
            .and_then(|shifts| {
                let before = shifts.partition_point(|(end, _)| *end <= offset);
                before.checked_sub(1).map(|index| shifts[index].1)
            })
            .unwrap_or(0);
        (
            self.names
                .get(&location.source)
                .cloned()
                .unwrap_or_default(),
            u32::try_from(i64::from(offset) + growth).unwrap_or(u32::MAX),
        )
    }
}

type Place = (String, u32);

fn place_in(project: &Project, location: Location) -> Place {
    (
        file_of(project, location.source),
        location.span.start().to_u32(),
    )
}

fn line_at(project: &Project, place: &Place) -> u32 {
    project
        .documents()
        .iter()
        .map(|document| document.source())
        .find(|source| source.name() == place.0)
        .and_then(|source| source.line_column(ByteOffset::new(place.1), ColumnUnit::Utf16CodeUnits))
        .map_or(0, |position| position.one_based_line)
}

fn problem_places(problems: &DocumentProblems, place: impl Fn(Span) -> u32) -> Vec<(u32, String)> {
    let mut places: Vec<(u32, String)> = problems
        .yaml_syntax_problems
        .iter()
        .map(|problem| {
            (
                place(problem.span),
                format!("{:?}", discriminant(&problem.kind)),
            )
        })
        .chain(problems.template_problems.iter().map(|problem| {
            (
                place(problem.span),
                format!("{:?}", discriminant(&problem.kind)),
            )
        }))
        .chain(problems.lowering_problems.iter().map(|problem| {
            (
                place(problem.span),
                format!("{:?}", discriminant(&problem.kind)),
            )
        }))
        .collect();
    places.sort();
    places
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Condition {
    Windows(bool),
    Runs(Place, bool),
    Caller(Place),
    Writes(Place, bool),
    UnlessAll(Vec<Condition>),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Declaration {
    kind: SymbolKind,
    location: Place,
    owner: Vec<Place>,
}

fn declarations(
    table: &SymbolTable,
    ids: &[SymbolId],
    place: &impl Fn(Location) -> Place,
) -> Vec<Declaration> {
    let mut found = Vec::new();
    for id in ids {
        let symbol = table.symbol(*id);
        for text in &symbol.declarations {
            let at = |span| {
                place(Location {
                    source: text.location.source,
                    span,
                })
            };
            let owner = match symbol.scope.owner {
                ScopeOwner::Repository | ScopeOwner::File { .. } => Vec::new(),
                ScopeOwner::Job { id, .. } => vec![at(id)],
                ScopeOwner::Step { job, step, .. } | ScopeOwner::ScriptOfStep { job, step, .. } => {
                    job.into_iter().chain([step]).map(at).collect()
                }
                ScopeOwner::UnresolvedCallee { uses, .. } => vec![at(uses)],
            };
            found.push(Declaration {
                kind: symbol.scope.kind,
                location: place(text.location),
                owner,
            });
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Meaning {
    Declared(Vec<Declaration>),
    Unresolved,
    Incomplete(
        Vec<Place>,
        Vec<(Vec<Condition>, Vec<Declaration>, Vec<Place>)>,
    ),
}

type Meanings = HashMap<Place, BTreeSet<(Vec<Condition>, Meaning)>>;

fn condition_identity(
    condition: &ResolutionCondition,
    place: &impl Fn(Location) -> Place,
) -> Condition {
    match condition {
        ResolutionCondition::Runner(platform) => {
            Condition::Windows(matches!(platform, RunnerPlatform::Windows))
        }
        ResolutionCondition::StepRuns(step) => Condition::Runs(place(*step), true),
        ResolutionCondition::StepIsSkipped(step) => Condition::Runs(place(*step), false),
        ResolutionCondition::CalledFrom(call) => Condition::Caller(place(*call)),
        ResolutionCondition::ScriptWrites(at) => Condition::Writes(place(*at), true),
        ResolutionCondition::ScriptDoesNotWrite(at) => Condition::Writes(place(*at), false),
        ResolutionCondition::UnlessAll(conditions) => Condition::UnlessAll(
            conditions
                .iter()
                .map(|condition| condition_identity(condition, place))
                .collect(),
        ),
    }
}

fn meanings_of(table: &SymbolTable, place: impl Fn(Location) -> Place) -> Meanings {
    let mut meanings: Meanings = HashMap::new();
    for reference in table.references() {
        let entry = meanings.entry(place(reference.text.location)).or_default();
        for resolution in &reference.resolutions {
            let conditions = resolution
                .conditions
                .iter()
                .map(|condition| condition_identity(condition, &place))
                .collect();
            let outcome = match &resolution.outcome {
                ResolutionOutcome::Declarations(ids) => {
                    Meaning::Declared(declarations(table, ids, &place))
                }
                ResolutionOutcome::Unresolved => Meaning::Unresolved,
                ResolutionOutcome::Incomplete {
                    analyses,
                    otherwise,
                } => Meaning::Incomplete(
                    analyses
                        .iter()
                        .map(|analysis| place(analysis.location()))
                        .collect(),
                    otherwise
                        .candidates()
                        .iter()
                        .map(|fallback| {
                            (
                                fallback
                                    .conditions
                                    .iter()
                                    .map(|condition| condition_identity(condition, &place))
                                    .collect(),
                                declarations(table, &fallback.declarations, &place),
                                fallback
                                    .unknown
                                    .iter()
                                    .flat_map(|analyses| analyses.iter())
                                    .map(|analysis| place(analysis.location()))
                                    .collect(),
                            )
                        })
                        .collect(),
                ),
            };
            entry.insert((conditions, outcome));
        }
    }
    meanings
}

fn plain_scalar_holds(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with([' ', '-', '?'])
        && !name.ends_with(' ')
        && name.chars().all(|character| {
            character.is_alphanumeric()
                || matches!(character, ' ' | '_' | '-' | '.' | '/' | '(' | ')')
        })
}

fn double_quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

fn edit_of(text: &SymbolText, new_name: &str) -> TextEdit {
    let quoted = text.location != text.place();
    let fits_inside_quotes = !new_name.contains(['"', '\'', '\\']);
    match (quoted, plain_scalar_holds(new_name), fits_inside_quotes) {
        (false, true, _) | (true, _, true) => TextEdit {
            location: text.place(),
            replacement: new_name.to_owned(),
        },
        (false, false, _) | (true, _, false) => TextEdit {
            location: text.location,
            replacement: double_quoted(new_name),
        },
    }
}

fn first_change(
    project: &Project,
    table: &SymbolTable,
    symbols: &BTreeSet<SymbolId>,
    shifts: &OffsetShifts,
    renamed: &Project,
    new_name: &str,
) -> Option<String> {
    let renamed_table = SymbolTable::of(renamed);
    let before = meanings_of(table, |location| shifts.after(location));
    let after = meanings_of(&renamed_table, |location| place_in(renamed, location));
    let mut changed: Vec<(&Place, String)> = Vec::new();
    for (place, meaning) in &before {
        match after.get(place) {
            Some(renamed_meaning) if renamed_meaning == meaning => {}
            Some(renamed_meaning) => {
                let what = match renamed_meaning
                    .difference(meaning)
                    .find_map(|(_, outcome)| match outcome {
                        Meaning::Declared(declarations) => declarations.first(),
                        Meaning::Unresolved | Meaning::Incomplete(..) => None,
                    }) {
                    Some(Declaration {
                        kind,
                        location: target,
                        ..
                    }) => format!(
                        "the {} on line {} of \"{}\"",
                        kind_of(*kind),
                        line_at(renamed, target),
                        target.0
                    ),
                    None => "nothing".to_owned(),
                };
                changed.push((place, format!("refers to {what}")));
            }
            None => changed.push((place, "loses a reference".to_owned())),
        }
    }
    for place in after.keys().filter(|place| !before.contains_key(*place)) {
        changed.push((place, format!("refers to \"{new_name}\"")));
    }
    changed.sort();
    if let Some((place, what)) = changed.first() {
        return Some(format!(
            "after the rename, line {} of \"{}\" {what}",
            line_at(renamed, place),
            place.0
        ));
    }
    for document in project.documents() {
        let name = document.source().name();
        let Some(renamed_document) = renamed
            .documents()
            .iter()
            .find(|renamed| renamed.source().name() == name)
        else {
            continue;
        };
        let problems_before = problem_places(document.problems(), |span| {
            shifts
                .after(Location {
                    source: document.source().id(),
                    span,
                })
                .1
        });
        let problems_after =
            problem_places(renamed_document.problems(), |span| span.start().to_u32());
        if let Some((offset, _)) = problems_after
            .iter()
            .find(|problem| !problems_before.contains(problem))
        {
            return Some(format!(
                "after the rename, \"{name}\" has a YAML problem on line {}",
                line_at(renamed, &(name.to_owned(), *offset))
            ));
        }
        if problems_before != problems_after {
            return Some(format!("after the rename, \"{name}\" loses a YAML problem"));
        }
    }
    let declared: BTreeSet<_> = renamed_table
        .symbols()
        .filter(|(_, symbol)| symbol.name == new_name)
        .flat_map(|(id, _)| {
            declarations(&renamed_table, &[id], &|location| {
                place_in(renamed, location)
            })
        })
        .collect();
    for declaration in declarations(
        table,
        &symbols.iter().copied().collect::<Vec<_>>(),
        &|location| shifts.after(location),
    ) {
        if !declared.contains(&declaration) {
            let place = &declaration.location;
            return Some(format!(
                "after the rename, line {} of \"{}\" declares no {} \"{new_name}\"",
                line_at(renamed, place),
                place.0,
                kind_of(declaration.kind)
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use actionlint_semantic::Action;
    use actionlint_semantic::ActionDeclaration;
    use actionlint_semantic::ActionIdentity;
    use actionlint_semantic::DocumentRole;
    use actionlint_semantic::ProjectBuilder;
    use actionlint_semantic::RemoteFileLocation;
    use actionlint_semantic::RemoteRepository;
    use actionlint_semantic::RemoteRepositoryHost;
    use actionlint_semantic::RemoteRevision;
    use actionlint_semantic::UsesResolution;
    use actionlint_workflow::model::DocumentKind;
    use indoc::indoc;

    use super::*;

    const PATH: &str = ".github/workflows/ci.yml";

    const JOBS: &str = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          other:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          publish:
            needs: build
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};

    fn project_of(text: &str) -> Project {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                PATH,
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        builder.build()
    }

    fn refusal_with(text: &str, reread_text: &str) -> String {
        let project = project_of(text);
        let source = project.documents()[0].source().id();
        let cursor = ByteOffset::from_usize(text.find("  build").unwrap() + 4).unwrap();
        let reread = |_: &[RenamedFile<'_>]| Ok(project_of(reread_text));
        rename_at(&project, source, cursor, "compile", &reread)
            .map(|rename| rename.map(|rename| rename.fix.edits().len()))
            .map_or_else(|refusal| refusal.message(), |edits| format!("{edits:?}"))
    }

    #[test]
    fn reread_refuses_changed_meanings_at_their_line() {
        let renamed = JOBS.replace("build", "compile");
        similar_asserts::assert_eq!(
            actual: [
                refusal_with(JOBS, &renamed),
                refusal_with(JOBS, &renamed.replace("needs: compile", "needs: other  ")),
                refusal_with(JOBS, &renamed.replace("needs: compile", "#            ")),
                refusal_with(JOBS, &renamed.replace("echo ok\n  other", "${{ 1 }\n  other")),
            ],
            expected: [
                "Some(2)".to_owned(),
                format!("after the rename, line 12 of \"{PATH}\" refers to the job id on line 7 of \"{PATH}\""),
                format!("after the rename, line 12 of \"{PATH}\" loses a reference"),
                format!("after the rename, \"{PATH}\" has a YAML problem on line 6"),
            ]
        );
    }

    #[test]
    fn reread_refuses_new_references_and_lost_yaml_problems() {
        let broken = format!(
            "{JOBS}  last:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ${{{{ 1 }}\n"
        );
        let renamed = broken.replace("build", "compile");
        similar_asserts::assert_eq!(
            actual: [
                refusal_with(JOBS, &format!("{}  last:\n    needs: compile\n", JOBS.replace("build", "compile"))),
                refusal_with(&broken, &renamed.replace("${{ 1 }", "echo ok")),
            ],
            expected: [
                format!("after the rename, line 17 of \"{PATH}\" refers to \"compile\""),
                format!("after the rename, \"{PATH}\" loses a YAML problem"),
            ]
        );
    }

    #[test]
    fn rename_refuses_remote_declarations() {
        let caller = indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: org/project/foo@dev
                    with:
                      tag: v1
        "#};
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                PATH,
                caller,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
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
                "name: foo\ndescription: foo\ninputs:\n  tag:\n    description: tag\nruns:\n  using: composite\n  steps: []\n",
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "foo".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let site = builder.uses_sites()[0].id;
        builder
            .resolve_uses(site, UsesResolution::Action(action))
            .unwrap();
        let project = builder.build();
        let source = project.documents()[0].source().id();
        let cursor = ByteOffset::from_usize(caller.find("tag:").unwrap() + 1).unwrap();
        similar_asserts::assert_eq!(
            actual: rename_target_at(&project, source, cursor).map_err(|refusal| refusal.message()),
            expected: Err(indoc! {r#"
                "tag" comes from "github.com/org/project/foo/action.yml@dev", outside this workspace

                help: rename "tag" in the repository of "github.com/org/project/foo/action.yml@dev" first"#}
                .to_owned())
        );
    }
}
