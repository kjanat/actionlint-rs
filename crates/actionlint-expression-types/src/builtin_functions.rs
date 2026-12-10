use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;

use crate::value_types::ValueType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BuiltinFunction {
    Case,
    Contains,
    EndsWith,
    Format,
    Join,
    StartsWith,
    ToJson,
    FromJson,
    HashFiles,
    Success,
    Always,
    Cancelled,
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MaximumArgumentCount {
    Bounded(usize),
    Unbounded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArgumentCountRange {
    pub minimum: usize,
    pub maximum: MaximumArgumentCount,
}

impl ArgumentCountRange {
    pub const fn between(minimum: usize, maximum: usize) -> Self {
        Self {
            minimum,
            maximum: MaximumArgumentCount::Bounded(maximum),
        }
    }

    pub const fn at_least(minimum: usize) -> Self {
        Self {
            minimum,
            maximum: MaximumArgumentCount::Unbounded,
        }
    }

    pub fn accepts(self, count: usize) -> bool {
        count >= self.minimum
            && match self.maximum {
                MaximumArgumentCount::Bounded(maximum) => count <= maximum,
                MaximumArgumentCount::Unbounded => true,
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FunctionPlacement {
    Everywhere,
    WhereTheSiteAllowsIt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParameterType {
    AnyValue,
    PrimitiveValue,
    ArrayOrPrimitiveValue,
    BooleanValue,
}

impl ParameterType {
    pub fn accepts(self, value_type: &ValueType) -> bool {
        match (self, value_type) {
            (Self::AnyValue, _) | (_, ValueType::Any) => true,
            (Self::PrimitiveValue, ValueType::Array(_) | ValueType::Object(_)) => false,
            (Self::PrimitiveValue, _) => true,
            (Self::ArrayOrPrimitiveValue, ValueType::Object(_)) => false,
            (Self::ArrayOrPrimitiveValue, _) => true,
            (Self::BooleanValue, ValueType::Boolean) => true,
            (Self::BooleanValue, _) => false,
        }
    }
}

/// The function table follows the functions that the runner registers.
///
/// - [`ExpressionConstants.cs`, lines 13 to 20][function-table]
///
/// [function-table]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/ExpressionConstants.cs#L13-L20
const CASE_ARGUMENTS: ArgumentCountRange = ArgumentCountRange::between(3, 255);
const FORMAT_ARGUMENTS: ArgumentCountRange = ArgumentCountRange::between(1, 255);
const JOIN_ARGUMENTS: ArgumentCountRange = ArgumentCountRange::between(1, 2);
const TWO_ARGUMENTS: ArgumentCountRange = ArgumentCountRange::between(2, 2);
const ONE_ARGUMENT: ArgumentCountRange = ArgumentCountRange::between(1, 1);
const HASH_FILES_ARGUMENTS: ArgumentCountRange = ArgumentCountRange::between(1, 255);
const NO_ARGUMENTS: ArgumentCountRange = ArgumentCountRange::between(0, 0);

impl BuiltinFunction {
    pub const ALL: [Self; 13] = [
        Self::Case,
        Self::Contains,
        Self::EndsWith,
        Self::Format,
        Self::Join,
        Self::StartsWith,
        Self::ToJson,
        Self::FromJson,
        Self::HashFiles,
        Self::Success,
        Self::Always,
        Self::Cancelled,
        Self::Failure,
    ];

    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Case => "case",
            Self::Contains => "contains",
            Self::EndsWith => "endsWith",
            Self::Format => "format",
            Self::Join => "join",
            Self::StartsWith => "startsWith",
            Self::ToJson => "toJSON",
            Self::FromJson => "fromJSON",
            Self::HashFiles => "hashFiles",
            Self::Success => "success",
            Self::Always => "always",
            Self::Cancelled => "cancelled",
            Self::Failure => "failure",
        }
    }

    pub fn from_spelling(spelling: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|function| equals_ordinal_ignore_case(function.canonical_name(), spelling))
    }

    pub const fn placement(self) -> FunctionPlacement {
        match self {
            Self::HashFiles | Self::Success | Self::Always | Self::Cancelled | Self::Failure => {
                FunctionPlacement::WhereTheSiteAllowsIt
            }
            Self::Case
            | Self::Contains
            | Self::EndsWith
            | Self::Format
            | Self::Join
            | Self::StartsWith
            | Self::ToJson
            | Self::FromJson => FunctionPlacement::Everywhere,
        }
    }

    pub const fn default_argument_counts(self) -> ArgumentCountRange {
        match self {
            Self::Case => CASE_ARGUMENTS,
            Self::Contains | Self::EndsWith | Self::StartsWith => TWO_ARGUMENTS,
            Self::Format => FORMAT_ARGUMENTS,
            Self::Join => JOIN_ARGUMENTS,
            Self::ToJson | Self::FromJson => ONE_ARGUMENT,
            Self::HashFiles => HASH_FILES_ARGUMENTS,
            Self::Success | Self::Always | Self::Cancelled | Self::Failure => NO_ARGUMENTS,
        }
    }

    pub fn parameter_type(self, index: usize, argument_count: usize) -> ParameterType {
        match (self, index) {
            (Self::Case, _) if index % 2 == 0 && index + 1 < argument_count => {
                ParameterType::BooleanValue
            }
            (Self::Contains | Self::Join, 0) => ParameterType::ArrayOrPrimitiveValue,
            (Self::Format, 0)
            | (
                Self::StartsWith | Self::EndsWith | Self::Join | Self::FromJson | Self::HashFiles,
                _,
            ) => ParameterType::PrimitiveValue,
            (
                Self::Case
                | Self::Contains
                | Self::Format
                | Self::ToJson
                | Self::Success
                | Self::Always
                | Self::Cancelled
                | Self::Failure,
                _,
            ) => ParameterType::AnyValue,
        }
    }
}
