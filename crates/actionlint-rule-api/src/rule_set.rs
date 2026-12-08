use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

use actionlint_diagnostic::{Diagnostic, DiagnosticCode, InvalidIdentifier, Location, RuleId};
use actionlint_semantic_facts::SemanticFacts;

use crate::context::RuleContext;
use crate::reporter::{Reporter, RuleDefect};
use crate::rule::{Rule, RuleMetadata};
use crate::subject::Subject;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidRuleDeclaration {
    InvalidRuleId(InvalidIdentifier),
    InvalidCode(InvalidIdentifier),
    DuplicateRuleId(RuleId),
    DuplicateCode { rule: RuleId, code: &'static str },
}

impl fmt::Display for InvalidRuleDeclaration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRuleId(error) | Self::InvalidCode(error) => error.fmt(formatter),
            Self::DuplicateRuleId(rule) => write!(formatter, "rule {rule} is declared twice"),
            Self::DuplicateCode { rule, code } => {
                write!(formatter, "rule {rule} declares code {code} twice")
            }
        }
    }
}

impl Error for InvalidRuleDeclaration {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleDeclaration {
    pub metadata: RuleMetadata,
    pub subject: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleRun {
    pub diagnostics: Vec<Diagnostic>,
    pub defects: Vec<RuleDefect>,
}

trait RegisteredRule {
    fn declaration(&self) -> RuleDeclaration;

    fn run(&self, rule: &RuleId, facts: &SemanticFacts<'_>, output: &mut RuleRun);
}

impl<R: Rule> RegisteredRule for R {
    fn declaration(&self) -> RuleDeclaration {
        RuleDeclaration {
            metadata: R::METADATA,
            subject: R::Subject::NAME,
        }
    }

    fn run(&self, rule: &RuleId, facts: &SemanticFacts<'_>, output: &mut RuleRun) {
        for occurrence in R::Subject::occurrences(facts) {
            let source = occurrence.scope.document.id().source();
            let alias_uses = occurrence.scope.alias_uses.to_vec();
            let (view, context) = RuleContext::new(facts.project(), occurrence);
            let mut reporter = Reporter::new(rule.clone(), R::METADATA.codes, source, alias_uses);
            self.check(&view, &context, &mut reporter);
            let (diagnostics, defects) = reporter.into_parts();
            output.diagnostics.extend(diagnostics);
            output.defects.extend(defects);
        }
    }
}

struct ValidatedRule {
    id: RuleId,
    rule: Box<dyn RegisteredRule>,
}

#[derive(Default)]
pub struct RuleSet {
    rules: Vec<ValidatedRule>,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_rule<R: Rule + 'static>(mut self, rule: R) -> Result<Self, InvalidRuleDeclaration> {
        let id = RuleId::new(R::METADATA.id).map_err(InvalidRuleDeclaration::InvalidRuleId)?;
        if self.rules.iter().any(|registered| registered.id == id) {
            return Err(InvalidRuleDeclaration::DuplicateRuleId(id));
        }
        let mut seen_codes = BTreeSet::new();
        for code in R::METADATA.codes {
            DiagnosticCode::new(code.name).map_err(InvalidRuleDeclaration::InvalidCode)?;
            if !seen_codes.insert(code.name) {
                return Err(InvalidRuleDeclaration::DuplicateCode {
                    rule: id,
                    code: code.name,
                });
            }
        }
        self.rules.push(ValidatedRule {
            id,
            rule: Box::new(rule),
        });
        Ok(self)
    }

    pub fn declarations(&self) -> Vec<RuleDeclaration> {
        self.rules
            .iter()
            .map(|registered| registered.rule.declaration())
            .collect()
    }

    pub fn run(&self, facts: &SemanticFacts<'_>) -> RuleRun {
        let mut output = RuleRun::default();
        for registered in &self.rules {
            registered.rule.run(&registered.id, facts, &mut output);
        }
        output.diagnostics = merged_by_origin(output.diagnostics);
        output
    }
}

fn merged_by_origin(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut merged: Vec<Diagnostic> = Vec::with_capacity(diagnostics.len());
    for diagnostic in diagnostics {
        let earlier = merged.iter_mut().find(|earlier| {
            earlier.rule() == diagnostic.rule()
                && earlier.code() == diagnostic.code()
                && earlier.severity() == diagnostic.severity()
                && earlier.origin() == diagnostic.origin()
                && earlier.message() == diagnostic.message()
        });
        let Some(earlier) = earlier else {
            merged.push(diagnostic);
            continue;
        };
        let mut through: Vec<Location> = earlier
            .reported_through()
            .iter()
            .chain(diagnostic.reported_through())
            .copied()
            .collect();
        through.sort_unstable();
        through.dedup();
        let combined = Diagnostic::new(
            earlier.rule().clone(),
            earlier.code().clone(),
            earlier.severity(),
            earlier.origin(),
            earlier.message(),
        );
        let combined = earlier
            .fixes()
            .iter()
            .cloned()
            .fold(combined, Diagnostic::with_fix);
        *earlier = through
            .into_iter()
            .fold(combined, Diagnostic::with_reported_through);
    }
    merged
}
