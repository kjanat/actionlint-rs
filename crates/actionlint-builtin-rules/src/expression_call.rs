use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_expression_semantics::{
    ArgumentCountRange, ExpressionProblemKind, JsonArgumentDefect, MaximumArgumentCount,
};
use actionlint_github_runner_compatibility::LooseJsonSyntaxErrorReason;
use actionlint_rule_api::{
    Expression, GithubRunEffect, ProposedEdit, ProposedFix, ReportedTextTag, Reporter, Rule,
    RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_semantic_facts::ExpressionOccurrence;
use actionlint_source_text::Span;

use crate::expression_rule_support::{analyzed_problems, character_name, source_span};
use crate::github_probe_runs;
use crate::pinned_sources;
use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};

pub struct ExpressionCall;

pub const FUNCTION_NAME_WITHOUT_CALL: RuleCode = RuleCode {
    name: "missing-call",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line("src/Sdk/Expressions/ExpressionParser.cs", 146),
    ),
};

pub const WRONG_ARGUMENT_COUNT: RuleCode = RuleCode {
    name: "argument-count",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line("src/Sdk/Expressions/ExpressionParser.cs", 346),
    ),
};

pub const FORMAT_STRING_DEFECT: RuleCode = RuleCode {
    name: "format-placeholder",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::FORMAT_PLACEHOLDER_WITHOUT_CLOSING_BRACE_PROBE],
        },
    ),
};

pub const UNREFERENCED_FORMAT_ARGUMENT: RuleCode = RuleCode {
    name: "unused-format-argument",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const INVALID_JSON_ARGUMENT: RuleCode = RuleCode {
    name: "invalid-json",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::INVALID_JSON_ARGUMENT_PROBE],
        },
    ),
};

pub const JSON_MEMBER_COLLISION: RuleCode = RuleCode {
    name: "json-member-collision",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const PERMISSIVE_JSON_ARGUMENT: RuleCode = RuleCode {
    name: "permissive-json",
    default_severity: Severity::Information,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ExpressionCall {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "expression-call",
        description: "Report function calls that the runner rejects or that fail when they run",
        codes: &[
            &FUNCTION_NAME_WITHOUT_CALL,
            &WRONG_ARGUMENT_COUNT,
            &FORMAT_STRING_DEFECT,
            &UNREFERENCED_FORMAT_ARGUMENT,
            &INVALID_JSON_ARGUMENT,
            &JSON_MEMBER_COLLISION,
            &PERMISSIVE_JSON_ARGUMENT,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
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
                            "\"{spelling}\" names the function {}, which needs parentheses to be called",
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
                        "{}() takes {} but {given} {} given",
                        function.canonical_name(),
                        accepted_counts(*accepted),
                        if *given == 1 {
                            "argument is"
                        } else {
                            "arguments are"
                        }
                    )
                    .into(),
                ),
                ExpressionProblemKind::EvenArgumentCountForCase { given } => (
                    &WRONG_ARGUMENT_COUNT,
                    format!(
                        "case() takes predicate and value pairs followed by a default, so its argument count is odd, but {given} arguments are given"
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
                        "format string \"{format}\" uses placeholder {{{placeholder}}} but only {supplied_argument_count} {} it",
                        if *supplied_argument_count == 1 {
                            "argument follows"
                        } else {
                            "arguments follow"
                        }
                    )
                    .into(),
                ),
                ExpressionProblemKind::InvalidFormatString { format } => (
                    &FORMAT_STRING_DEFECT,
                    format!(
                        "format string \"{format}\" has a brace that is neither a placeholder like {{0}} nor escaped as {{{{ or }}}}"
                    )
                    .into(),
                ),
                ExpressionProblemKind::UnsupportedFormatSpecifier { format, specifier } => (
                    &FORMAT_STRING_DEFECT,
                    format!(
                        "format string \"{format}\" uses format specifier \"{specifier}\", which the runner rejects"
                    )
                    .into(),
                ),
                ExpressionProblemKind::FormatArgumentNotReferenced {
                    format,
                    argument_index,
                } => (
                    &UNREFERENCED_FORMAT_ARGUMENT,
                    format!(
                        "format string \"{format}\" has no placeholder {{{argument_index}}}, so this argument is never used"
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
                        "fromJSON() object members \"{first_spelling}\" and \"{second_spelling}\" have the same name without case, so expressions read only one of them"
                    )
                    .into(),
                ),
                ExpressionProblemKind::LenientJsonArgument => (
                    &PERMISSIVE_JSON_ARGUMENT,
                    "the runner reads this fromJSON() argument with its lenient JSON reader, and a strict JSON parser rejects it".into(),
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
                | ExpressionProblemKind::IndexAccessOnNonCollection { .. }
                | ExpressionProblemKind::CompositeIndex { .. }
                | ExpressionProblemKind::ObjectFilterOnPrimitive { .. } => continue,
            };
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
            return "fromJSON() fails on this string because the runner does not read JSON constructors like new Date()".to_owned();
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
    format!("fromJSON() fails on this string because {reason} at byte {byte_offset}")
}
