mod builtin_functions;
mod constant_evaluation;
mod context_names;
mod expression_problems;
mod expression_sites;
mod format_strings;
mod strict_json;
mod taint;
mod type_inference;
mod value_types;

pub use crate::builtin_functions::{
    ArgumentCountRange, BuiltinFunction, FunctionPlacement, MaximumArgumentCount, ParameterType,
};
pub use crate::constant_evaluation::{ConstantValue, evaluate_constant};
pub use crate::context_names::ContextName;
pub use crate::expression_problems::{
    ConfigurationVariableNameDefect, ExpressionProblem, ExpressionProblemKind, JsonArgumentDefect,
};
pub use crate::expression_sites::{ExpressionSite, SiteAvailability, SpecialFunctionAvailability};
pub use crate::format_strings::{FormatStringScan, scan_format_string};
pub use crate::taint::{
    TaintSource, TaintedValue, ValueShape, tainted_values_in_rendered_text,
    tainted_values_reaching_result,
};
pub use crate::type_inference::{
    ContextTypes, ExpressionAnalysis, ExpressionEnvironment, analyze_expression,
};
pub use crate::value_types::{
    ArrayOrigin, ArrayType, ObjectProperty, ObjectType, OtherProperties, ValueType,
};
