mod context_availability;
mod cron_expression;
mod cron_schedule;
mod executable_bit;
mod expression_call;
mod expression_reference;
mod expression_rule_support;
mod expression_syntax;
mod expression_type;
mod if_condition;
mod mapping_position_names;
mod required_input;
mod shell_name;
mod shellcheck_scripts;
mod syntax_check;
#[cfg(test)]
mod syntax_check_tests;
mod unknown_input;
mod unpinned_reference;
mod workflow_call;
mod yaml_syntax_codes;
mod yaml_syntax_problem_wording;
#[cfg(test)]
mod yaml_syntax_problem_wording_tests;

use actionlint_rule_api::{InvalidRuleDeclaration, RuleSet};

pub use crate::context_availability::{
    CONTEXT_NOT_AVAILABLE, ContextAvailability, FUNCTION_NOT_AVAILABLE,
};
pub use crate::cron_schedule::{
    CronSchedule, INVALID_CRON_EXPRESSION, SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES,
};
pub use crate::executable_bit::{ExecutableBit, SCRIPT_WITHOUT_EXECUTABLE_BIT};
pub use crate::expression_call::{
    ExpressionCall, FORMAT_STRING_DEFECT, FUNCTION_NAME_WITHOUT_CALL, INVALID_JSON_ARGUMENT,
    JSON_MEMBER_COLLISION, UNREFERENCED_FORMAT_ARGUMENT, WRONG_ARGUMENT_COUNT,
};
pub use crate::expression_reference::{
    ExpressionReference, INVALID_CONFIGURATION_VARIABLE_NAME, UNKNOWN_CONTEXT, UNKNOWN_FUNCTION,
    UNKNOWN_PROPERTY,
};
pub use crate::expression_syntax::{ExpressionSyntax, INVALID_EXPRESSION_SYNTAX};
pub use crate::expression_type::{ARGUMENT_TYPE_MISMATCH, ExpressionType, OPERAND_TYPE_MISMATCH};
pub use crate::if_condition::{CONSTANT_CONDITION, IfCondition, TEXT_AROUND_EXPRESSION};
pub use crate::required_input::{REQUIRED_INPUT_NOT_SUPPLIED, RequiredInput};
pub use crate::shell_name::{
    SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER, ShellName, UNKNOWN_SHELL_NAME,
};
pub use crate::shellcheck_scripts::{
    SHELLCHECK_ERROR, SHELLCHECK_INFORMATION, SHELLCHECK_STYLE, SHELLCHECK_WARNING,
    ShellCheckScripts,
};
pub use crate::syntax_check::SyntaxCheck;
pub use crate::unknown_input::{INPUT_NOT_DECLARED_BY_ACTION, UnknownInput};
pub use crate::unpinned_reference::{
    ACTION_NOT_PINNED_TO_COMMIT, CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
    REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT, UnpinnedReference,
};
pub use crate::workflow_call::{
    INPUT_NOT_DECLARED_BY_WORKFLOW, REQUIRED_SECRET_NOT_SUPPLIED,
    REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED, SECRET_NOT_DECLARED_BY_WORKFLOW, WorkflowCall,
};

pub fn builtin_rule_set() -> Result<RuleSet, InvalidRuleDeclaration> {
    RuleSet::new()
        .with_rule(SyntaxCheck)?
        .with_rule(UnpinnedReference)?
        .with_rule(CronSchedule)?
        .with_rule(ShellName)?
        .with_rule(UnknownInput)?
        .with_rule(RequiredInput)?
        .with_rule(WorkflowCall)?
        .with_rule(ShellCheckScripts)?
        .with_rule(ExecutableBit)?
        .with_rule(ExpressionSyntax)?
        .with_rule(ExpressionReference)?
        .with_rule(ContextAvailability)?
        .with_rule(ExpressionCall)?
        .with_rule(ExpressionType)?
        .with_rule(IfCondition)
}
