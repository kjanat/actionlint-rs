use actionlint_diagnostics::source_text::RangeLookup;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::document_reading::TemplateProblem;
use actionlint_workflow_documents::lowering::LoweringProblem;
use actionlint_yaml_syntax::YamlSyntaxProblem;

use crate::documents::DocumentProblems;
use crate::documents::ProjectDocument;

/// Finds the problems in a part of a document without a look at the other problems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProblemLookup {
    yaml_syntax_problems: RangeLookup,
    template_problems: RangeLookup,
    lowering_problems: RangeLookup,
}

impl ProblemLookup {
    pub(crate) fn of(problems: &DocumentProblems) -> Self {
        Self {
            yaml_syntax_problems: RangeLookup::of_spans(
                problems
                    .yaml_syntax_problems
                    .iter()
                    .map(|problem| problem.span),
            ),
            template_problems: RangeLookup::of_spans(
                problems
                    .template_problems
                    .iter()
                    .map(|problem| problem.span),
            ),
            lowering_problems: RangeLookup::of_spans(
                problems
                    .lowering_problems
                    .iter()
                    .map(|problem| problem.span),
            ),
        }
    }
}

fn numbered<Problem>(problems: &[Problem], numbers: Vec<usize>) -> impl Iterator<Item = &Problem> {
    numbers
        .into_iter()
        .filter_map(|number| problems.get(number))
}

impl ProjectDocument {
    pub fn yaml_syntax_problems_inside(
        &self,
        span: Span,
    ) -> impl Iterator<Item = &YamlSyntaxProblem> {
        numbered(
            &self.problems().yaml_syntax_problems,
            self.problem_lookup().yaml_syntax_problems.inside(span),
        )
    }

    pub fn template_problems_inside(&self, span: Span) -> impl Iterator<Item = &TemplateProblem> {
        numbered(
            &self.problems().template_problems,
            self.problem_lookup().template_problems.inside(span),
        )
    }

    pub fn lowering_problems_inside(&self, span: Span) -> impl Iterator<Item = &LoweringProblem> {
        numbered(
            &self.problems().lowering_problems,
            self.problem_lookup().lowering_problems.inside(span),
        )
    }
}
