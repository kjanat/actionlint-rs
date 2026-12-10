use actionlint_github_runner_compatibility::LooseJsonSyntaxErrorReason;
use actionlint_source_text::Span;

use crate::builtin_functions::{ArgumentCountRange, BuiltinFunction, ParameterType};
use crate::context_names::ContextName;
use crate::value_types::ValueType;

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionProblem {
    pub kind: ExpressionProblemKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigurationVariableNameDefect {
    ReservedGithubPrefix,
    CharacterOutsideLettersDigitsAndUnderscore { character: char },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonArgumentDefect {
    Syntax {
        reason: LooseJsonSyntaxErrorReason,
        byte_offset: usize,
    },
    UnsupportedConstructor,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionProblemKind {
    UnknownContext {
        spelling: String,
    },
    FunctionNameWithoutCall {
        function: BuiltinFunction,
        spelling: String,
    },
    ContextNotAvailable {
        context: ContextName,
        spelling: String,
        available: &'static [ContextName],
    },
    UnknownFunction {
        spelling: String,
    },
    SpecialFunctionNotAvailable {
        function: BuiltinFunction,
        spelling: String,
    },
    WrongArgumentCount {
        function: BuiltinFunction,
        given: usize,
        accepted: ArgumentCountRange,
    },
    EvenArgumentCountForCase {
        given: usize,
    },
    ArgumentTypeMismatch {
        function: BuiltinFunction,
        argument_position: usize,
        expected: ParameterType,
        found: ValueType,
    },
    FormatPlaceholderWithoutArgument {
        format: String,
        placeholder: usize,
        supplied_argument_count: usize,
    },
    InvalidFormatString {
        format: String,
    },
    FormatArgumentNotReferenced {
        format: String,
        argument_index: usize,
    },
    UnsupportedFormatSpecifier {
        format: String,
        specifier: String,
    },
    InvalidJsonArgument {
        defect: JsonArgumentDefect,
    },
    JsonMemberCollision {
        first_spelling: String,
        second_spelling: String,
    },
    LenientJsonArgument,
    UnknownProperty {
        property: String,
        receiver: ValueType,
    },
    UndocumentedProperty {
        property: String,
        receiver: ValueType,
    },
    PropertyAccessOnNonObject {
        property: String,
        found: ValueType,
    },
    PropertyFilterOnNonObjectElements {
        property: String,
        element: ValueType,
    },
    IndexAccessOnNonCollection {
        found: ValueType,
    },
    CompositeIndex {
        found: ValueType,
    },
    ObjectFilterOnPrimitive {
        found: ValueType,
    },
    InvalidConfigurationVariableName {
        name: String,
        defect: ConfigurationVariableNameDefect,
    },
}
