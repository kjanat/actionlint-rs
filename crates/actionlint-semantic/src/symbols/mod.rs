mod reading;

use std::collections::HashMap;

use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_workflow::model_queries::RunnerPlatform;

use crate::documents::DocumentId;
use crate::project::Project;
use crate::scripts::ScriptReaderChoice;
use crate::scripts::UnlistedEnvironmentReadForm;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SymbolKind {
    WorkflowName,
    Job,
    Step,
    JobOutput,
    StepOutput,
    WorkflowCallInput,
    WorkflowDispatchInput,
    WorkflowSecret,
    WorkflowOutput,
    ActionInput,
    ActionOutput,
    MatrixKey,
    ServiceContainer,
    EnvironmentVariable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ScopeOwner {
    Repository,
    File {
        document: DocumentId,
    },
    Job {
        document: DocumentId,
        id: Span,
    },
    Step {
        document: DocumentId,
        job: Option<Span>,
        step: Span,
    },
    ScriptOfStep {
        document: DocumentId,
        job: Option<Span>,
        step: Span,
    },
    UnresolvedCallee {
        document: DocumentId,
        uses: Span,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolScope {
    pub kind: SymbolKind,
    pub owner: ScopeOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameText {
    Verbatim(Location),
    WrittenOtherwise,
    WrittenByAScript,
    AssignedByAScript,
    UsedByAScriptInAnotherForm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SymbolText {
    pub location: Location,
    pub name: NameText,
}

impl SymbolText {
    pub fn place(&self) -> Location {
        match self.name {
            NameText::Verbatim(name) => name,
            NameText::WrittenOtherwise
            | NameText::WrittenByAScript
            | NameText::AssignedByAScript
            | NameText::UsedByAScriptInAnotherForm => self.location,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameComparison {
    IgnoringCase,
    Exact,
}

impl NameComparison {
    pub fn matches(self, left: &str, right: &str) -> bool {
        match self {
            Self::IgnoringCase => ordinal_ignore_case_key(left) == ordinal_ignore_case_key(right),
            Self::Exact => left == right,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncompleteAnalysis {
    Expression {
        expression: Location,
    },
    ScriptWithoutReader {
        script: Location,
        shell: ScriptReaderChoice,
    },
    UnlistedEnvironmentRead {
        read: Location,
        form: UnlistedEnvironmentReadForm,
    },
    ScriptWritesUnknownText {
        script: Location,
    },
    ActionCode {
        runs: Location,
    },
    UnresolvedCallee {
        uses: Location,
    },
    InheritedSecrets {
        inherit: Location,
    },
}

impl IncompleteAnalysis {
    pub fn location(&self) -> Location {
        match self {
            Self::Expression {
                expression: location,
            }
            | Self::ScriptWithoutReader {
                script: location, ..
            }
            | Self::UnlistedEnvironmentRead { read: location, .. }
            | Self::ScriptWritesUnknownText { script: location }
            | Self::ActionCode { runs: location }
            | Self::UnresolvedCallee { uses: location }
            | Self::InheritedSecrets { inherit: location } => *location,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncompleteAnalyses {
    earliest: IncompleteAnalysis,
    later: Vec<IncompleteAnalysis>,
}

impl IncompleteAnalyses {
    pub fn of(analysis: IncompleteAnalysis) -> Self {
        Self {
            earliest: analysis,
            later: Vec::new(),
        }
    }

    pub fn earliest(&self) -> &IncompleteAnalysis {
        &self.earliest
    }

    pub fn iter(&self) -> impl Iterator<Item = &IncompleteAnalysis> {
        std::iter::once(&self.earliest).chain(&self.later)
    }

    pub fn add(&mut self, analysis: IncompleteAnalysis) {
        if self.iter().any(|known| *known == analysis) {
            return;
        }
        if analysis.location() < self.earliest.location() {
            let previous = std::mem::replace(&mut self.earliest, analysis);
            self.later.push(previous);
        } else {
            self.later.push(analysis);
        }
    }

    pub fn add_all(&mut self, other: &Self) {
        for analysis in other.iter() {
            self.add(analysis.clone());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionCondition {
    Runner(RunnerPlatform),
    StepRuns(Location),
    StepIsSkipped(Location),
    CalledFrom(Location),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionOutcome {
    Declarations(Vec<SymbolId>),
    Unresolved,
    Incomplete {
        analyses: IncompleteAnalyses,
        otherwise: Vec<SymbolId>,
    },
}

impl ResolutionOutcome {
    pub fn symbols(&self) -> impl Iterator<Item = SymbolId> + '_ {
        let ids: &[SymbolId] = match self {
            Self::Declarations(ids) | Self::Incomplete { otherwise: ids, .. } => ids,
            Self::Unresolved => &[],
        };
        ids.iter().copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub conditions: Vec<ResolutionCondition>,
    pub outcome: ResolutionOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub scope: SymbolScope,
    pub name: String,
    pub declarations: Vec<SymbolText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolReference {
    pub scopes: Vec<SymbolScope>,
    pub name: String,
    pub text: SymbolText,
    pub comparison: NameComparison,
    pub resolutions: Vec<Resolution>,
    pub bindings: Vec<Location>,
}

impl SymbolReference {
    pub fn declarations(&self) -> impl Iterator<Item = SymbolId> + '_ {
        self.resolutions
            .iter()
            .flat_map(|resolution| match &resolution.outcome {
                ResolutionOutcome::Declarations(ids) => ids.as_slice(),
                ResolutionOutcome::Unresolved | ResolutionOutcome::Incomplete { .. } => &[],
            })
            .copied()
    }

    pub fn is_resolved(&self) -> bool {
        self.declarations().next().is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownReference {
    pub analysis: IncompleteAnalysis,
    pub scopes: Vec<SymbolScope>,
    pub may_read: Vec<SymbolId>,
}

#[derive(Debug, Clone, Default)]
pub struct SymbolTable {
    symbols: Vec<Symbol>,
    references: Vec<SymbolReference>,
    references_of_symbols: Vec<Vec<usize>>,
    symbols_by_scope: HashMap<SymbolScope, Vec<SymbolId>>,
    references_by_scope: HashMap<SymbolScope, Vec<usize>>,
    unknown_declarations: HashMap<SymbolScope, IncompleteAnalyses>,
    unknown_references: Vec<UnknownReference>,
}

impl SymbolTable {
    pub fn of(project: &Project) -> Self {
        reading::read_symbols(project)
    }

    pub fn symbol(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id.0]
    }

    pub fn symbols(&self) -> impl Iterator<Item = (SymbolId, &Symbol)> {
        self.symbols
            .iter()
            .enumerate()
            .map(|(index, symbol)| (SymbolId(index), symbol))
    }

    pub fn references(&self) -> &[SymbolReference] {
        &self.references
    }

    pub fn references_to(&self, id: SymbolId) -> impl Iterator<Item = &SymbolReference> {
        self.references_of_symbols[id.0]
            .iter()
            .map(|index| &self.references[*index])
    }

    pub fn symbols_in(&self, scope: SymbolScope) -> impl Iterator<Item = (SymbolId, &Symbol)> {
        self.symbols_by_scope
            .get(&scope)
            .into_iter()
            .flatten()
            .map(|id| (*id, self.symbol(*id)))
    }

    pub fn references_searching(
        &self,
        scope: SymbolScope,
    ) -> impl Iterator<Item = &SymbolReference> {
        self.references_by_scope
            .get(&scope)
            .into_iter()
            .flatten()
            .map(|index| &self.references[*index])
    }

    pub fn unknown_declarations_in(&self, scope: SymbolScope) -> Option<&IncompleteAnalyses> {
        self.unknown_declarations.get(&scope)
    }

    pub fn unknown_references(&self) -> &[UnknownReference] {
        &self.unknown_references
    }

    pub fn symbols_at(&self, source: SourceId, offset: ByteOffset) -> Vec<SymbolId> {
        let holds = |text: &SymbolText| {
            let place = text.place();
            place.source == source && place.span.start() <= offset && offset <= place.span.end()
        };
        let mut found: Vec<SymbolId> = self
            .symbols()
            .filter(|(_, symbol)| symbol.declarations.iter().any(holds))
            .map(|(id, _)| id)
            .chain(
                self.references
                    .iter()
                    .filter(|reference| holds(&reference.text))
                    .flat_map(SymbolReference::declarations),
            )
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}
