use actionlint_diagnostic::Severity;

use crate::context::RuleContext;
use crate::reporter::Reporter;
use crate::subject::{Subject, SubjectView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuleCode {
    pub name: &'static str,
    pub default_severity: Severity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuleMetadata {
    pub id: &'static str,
    pub description: &'static str,
    pub codes: &'static [&'static RuleCode],
}

pub trait Rule {
    type Subject: Subject;

    const METADATA: RuleMetadata;

    fn check<'project>(
        &self,
        subject: &SubjectView<'project, Self::Subject>,
        context: &RuleContext<'project, Self::Subject>,
        report: &mut Reporter,
    );
}
