mod reading;
mod script_records;

use std::collections::HashMap;

use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::runner_values::ordinal_ignore_case_key;

use crate::documents::DocumentId;
use crate::project::Project;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnseenNames {
    DecidedAtRunTime(Location),
    InAnUnreadScript(Location),
    InActionCode(Location),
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
    pub targets: Vec<SymbolId>,
    pub bindings: Vec<Location>,
}

impl SymbolReference {
    pub fn is_resolved(&self) -> bool {
        !self.targets.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
pub struct SymbolTable {
    symbols: Vec<Symbol>,
    references: Vec<SymbolReference>,
    references_of_symbols: Vec<Vec<usize>>,
    symbols_by_scope: HashMap<SymbolScope, Vec<SymbolId>>,
    references_by_scope: HashMap<SymbolScope, Vec<usize>>,
    scopes_with_unseen_names: HashMap<SymbolScope, UnseenNames>,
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

    pub fn unseen_names(&self, scope: SymbolScope) -> Option<UnseenNames> {
        self.scopes_with_unseen_names.get(&scope).copied()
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
                    .flat_map(|reference| reference.targets.iter().copied()),
            )
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}
