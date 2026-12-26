use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::builtin_functions::ArgumentCountRange;
use actionlint_github_actions_expressions::builtin_functions::MaximumArgumentCount;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::expression_problems::JsonArgumentDefect;
use actionlint_github_actions_expressions::runner_values::LooseJsonSyntaxErrorReason;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_source_text::Span;

use crate::expression_rule_support::EventNamesAndSubexpressionTypes;
use crate::expression_rule_support::PossibleEventNames;
use crate::expression_rule_support::analyzed_problems;
use crate::expression_rule_support::character_name;
use crate::expression_rule_support::event_names_a_run_of_the_workflow_can_have;
use crate::expression_rule_support::operand_spans_the_runner_never_evaluates;
use crate::expression_rule_support::owning_workflow;
use crate::expression_rule_support::source_span;
use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::report_with_fix_when_available;

pub struct ExpressionCall;

pub const FUNCTION_NAME_WITHOUT_CALL: RuleCode = RuleCode::new("missing-call", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const WRONG_ARGUMENT_COUNT: RuleCode = RuleCode::new("argument-count", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const FORMAT_STRING_DEFECT: RuleCode = RuleCode::new("format-placeholder", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const UNREFERENCED_FORMAT_ARGUMENT: RuleCode =
    RuleCode::new("unused-format-argument", Severity::Warning).reporting_text_without_effect();

pub const INVALID_JSON_ARGUMENT: RuleCode = RuleCode::new("invalid-json", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const JSON_MEMBER_COLLISION: RuleCode =
    RuleCode::new("json-member-collision", Severity::Warning);

pub const PERMISSIVE_JSON_ARGUMENT: RuleCode =
    RuleCode::new("permissive-json", Severity::Information);

impl Rule for ExpressionCall {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "expression-call",
        "Report function calls that the runner rejects or that fail when they run",
        &[
            &FUNCTION_NAME_WITHOUT_CALL,
            &WRONG_ARGUMENT_COUNT,
            &FORMAT_STRING_DEFECT,
            &UNREFERENCED_FORMAT_ARGUMENT,
            &INVALID_JSON_ARGUMENT,
            &JSON_MEMBER_COLLISION,
            &PERMISSIVE_JSON_ARGUMENT,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let event_names =
            event_names_a_run_of_the_workflow_can_have(owning_workflow(subject.owner));
        let possible_event_names = match &event_names {
            Some(names) => PossibleEventNames::OneOf(names),
            None => PossibleEventNames::Any,
        };
        let analysis = match &subject.meaning {
            ExpressionMeaning::Analyzed(analysis) => Some(analysis),
            ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors => None,
        };
        let never_evaluated = operand_spans_the_runner_never_evaluates(
            &subject.expression.expression,
            EventNamesAndSubexpressionTypes {
                possible_event_names,
                analysis,
            },
        );
        for problem in analyzed_problems(subject) {
            let span = source_span(subject.expression, problem.span);
            let mut fix = None;
            let (code, message): (_, DiagnosticWording) = match &problem.kind {
                ExpressionProblemKind::FunctionNameWithoutCall { function, spelling } => {
                    let takes_no_arguments = function.default_argument_counts().maximum
                        == MaximumArgumentCount::Bounded(0);
                    if takes_no_arguments {
                        fix = empty_call_fix(context, span, spelling);
                    }
                    (
                        &FUNCTION_NAME_WITHOUT_CALL,
                        format!(
                            "function {} needs parentheses",
                            function.canonical_name()
                        )
                        .into(),
                    )
                }
                ExpressionProblemKind::WrongArgumentCount {
                    function,
                    given,
                    accepted,
                } => (
                    &WRONG_ARGUMENT_COUNT,
                    format!(
                        "{}() takes {}, this has {given}",
                        function.canonical_name(),
                        accepted_counts(*accepted)
                    )
                    .into(),
                ),
                ExpressionProblemKind::EvenArgumentCountForCase { given } => (
                    &WRONG_ARGUMENT_COUNT,
                    format!(
                        "case() needs an odd number of arguments, this has {given}"
                    )
                    .into(),
                ),
                ExpressionProblemKind::FormatPlaceholderWithoutArgument {
                    format,
                    placeholder,
                    supplied_argument_count,
                } => (
                    &FORMAT_STRING_DEFECT,
                    format!(
                        "\"{format}\" uses {{{placeholder}}}, but format() gets only {supplied_argument_count} {}",
                        if *supplied_argument_count == 1 {
                            "value"
                        } else {
                            "values"
                        }
                    )
                    .into(),
                ),
                ExpressionProblemKind::InvalidFormatString { format } => (
                    &FORMAT_STRING_DEFECT,
                    format!(
                        "\"{format}\" has a loose brace, write {{{{ or }}}} to keep one in the text"
                    )
                    .into(),
                ),
                ExpressionProblemKind::UnsupportedFormatSpecifier { format, specifier } => (
                    &FORMAT_STRING_DEFECT,
                    format!(
                        "format() can't use \"{specifier}\" in \"{format}\""
                    )
                    .into(),
                ),
                ExpressionProblemKind::FormatArgumentNotReferenced {
                    format,
                    argument_index,
                } => (
                    &UNREFERENCED_FORMAT_ARGUMENT,
                    format!(
                        "\"{format}\" has no {{{argument_index}}}, so this value is never used"
                    )
                    .into(),
                ),
                ExpressionProblemKind::InvalidJsonArgument { defect } => {
                    (&INVALID_JSON_ARGUMENT, json_defect_message(defect).into())
                }
                ExpressionProblemKind::JsonMemberCollision {
                    first_spelling,
                    second_spelling,
                } => (
                    &JSON_MEMBER_COLLISION,
                    format!(
                        "\"{first_spelling}\" and \"{second_spelling}\" are the same name to GitHub, you can only read one of them"
                    )
                    .into(),
                ),
                ExpressionProblemKind::LenientJsonArgument => (
                    &PERMISSIVE_JSON_ARGUMENT,
                    "fromJSON() reads this, other JSON parsers won't".into(),
                ),
                ExpressionProblemKind::UnknownContext { .. }
                | ExpressionProblemKind::UnknownProperty { .. }
                | ExpressionProblemKind::UndocumentedProperty { .. }
                | ExpressionProblemKind::UnknownFunction { .. }
                | ExpressionProblemKind::InvalidConfigurationVariableName { .. }
                | ExpressionProblemKind::ContextNotAvailable { .. }
                | ExpressionProblemKind::SpecialFunctionNotAvailable { .. }
                | ExpressionProblemKind::ArgumentTypeMismatch { .. }
                | ExpressionProblemKind::PropertyAccessOnNonObject { .. }
                | ExpressionProblemKind::PropertyFilterOnNonObjectElements { .. }
                | ExpressionProblemKind::ObjectFilterOnPrimitive { .. } => continue,
            };
            let fails_only_when_evaluated =
                code.github_rejection == Some(GithubRejection::WhereGithubEvaluatesThePlace);
            if fails_only_when_evaluated
                && never_evaluated
                    .iter()
                    .any(|operand| operand.contains_span(problem.span))
            {
                continue;
            }
            report_with_fix_when_available(report, code, span, message, fix);
        }
    }
}

fn empty_call_fix(
    context: &RuleContext<'_, Expression>,
    span: Span,
    spelling: &str,
) -> Option<ProposedFix> {
    (editable_source_text(context, span)? == spelling).then(|| ProposedFix {
        title: format!("Write \"{spelling}()\""),
        applicability: FixApplicability::Safe,
        edits: vec![ProposedEdit {
            span: Span::empty_at(span.end()),
            replacement: "()".to_owned(),
        }],
    })
}

fn accepted_counts(accepted: ArgumentCountRange) -> String {
    let plural = |count: usize| if count == 1 { "argument" } else { "arguments" };
    match accepted.maximum {
        MaximumArgumentCount::Bounded(maximum) if maximum == accepted.minimum => {
            format!("{maximum} {}", plural(maximum))
        }
        MaximumArgumentCount::Bounded(maximum) => {
            format!("{} to {maximum} arguments", accepted.minimum)
        }
        MaximumArgumentCount::Unbounded => {
            format!("at least {} {}", accepted.minimum, plural(accepted.minimum))
        }
    }
}

fn json_defect_message(defect: &JsonArgumentDefect) -> String {
    let (reason, byte_offset) = match defect {
        JsonArgumentDefect::UnsupportedConstructor => {
            return "fromJSON() can't read constructors like new Date()".to_owned();
        }
        JsonArgumentDefect::Syntax {
            reason,
            byte_offset,
        } => (reason, byte_offset),
    };
    let reason = match reason {
        LooseJsonSyntaxErrorReason::InvalidComment => "a comment is malformed".to_owned(),
        LooseJsonSyntaxErrorReason::UnterminatedComment => "a comment is not closed".to_owned(),
        LooseJsonSyntaxErrorReason::NestingTooDeep => {
            "the value nests deeper than 64 levels".to_owned()
        }
        LooseJsonSyntaxErrorReason::ExpectedValue => "a value is missing".to_owned(),
        LooseJsonSyntaxErrorReason::InvalidLiteral => "a literal is misspelled".to_owned(),
        LooseJsonSyntaxErrorReason::InvalidCharacterAfterLiteral { found } => {
            format!("a literal is followed by {}", character_name(*found))
        }
        LooseJsonSyntaxErrorReason::InvalidNumberCharacter { found } => {
            format!("a number contains {}", character_name(*found))
        }
        LooseJsonSyntaxErrorReason::InvalidNonDecimalInteger => {
            "a hexadecimal or octal integer is malformed".to_owned()
        }
        LooseJsonSyntaxErrorReason::InvalidNumber => "a number is malformed".to_owned(),
        LooseJsonSyntaxErrorReason::IntegerTooLong => "an integer has too many digits".to_owned(),
        LooseJsonSyntaxErrorReason::InvalidStringEscape => {
            "a string has an invalid escape".to_owned()
        }
        LooseJsonSyntaxErrorReason::UnterminatedString => "a string is not closed".to_owned(),
        LooseJsonSyntaxErrorReason::IncompleteUnicodeEscape => {
            "a \\u escape has fewer than four hexadecimal digits".to_owned()
        }
        LooseJsonSyntaxErrorReason::InvalidUnicodeEscape => "a \\u escape is invalid".to_owned(),
        LooseJsonSyntaxErrorReason::ExpectedMemberName => {
            "an object member name is missing".to_owned()
        }
        LooseJsonSyntaxErrorReason::ExpectedColonAfterMemberName => {
            "\":\" is missing after an object member name".to_owned()
        }
        LooseJsonSyntaxErrorReason::ExpectedCommaOrObjectEnd => {
            "\",\" or \"}\" is missing in an object".to_owned()
        }
        LooseJsonSyntaxErrorReason::ExpectedConstructorOpeningParenthesis => {
            "\"(\" is missing after a constructor name".to_owned()
        }
        LooseJsonSyntaxErrorReason::ExpectedCommaOrArrayEnd => {
            "\",\" or \"]\" is missing in an array".to_owned()
        }
    };
    format!("invalid JSON, {reason} at byte {byte_offset}")
}
