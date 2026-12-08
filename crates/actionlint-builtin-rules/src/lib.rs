mod cron_expression;
mod cron_schedule;
mod executable_bit;
mod mapping_position_names;
mod shell_name;
mod syntax_check;
#[cfg(test)]
mod syntax_check_tests;
mod unknown_input;
mod unpinned_reference;
mod yaml_syntax_codes;
mod yaml_syntax_problem_wording;
#[cfg(test)]
mod yaml_syntax_problem_wording_tests;

use actionlint_rule_api::{InvalidRuleDeclaration, RuleSet};

pub use crate::cron_schedule::{
    CronSchedule, INVALID_CRON_EXPRESSION, SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES,
};
pub use crate::executable_bit::{ExecutableBit, SCRIPT_WITHOUT_EXECUTABLE_BIT};
pub use crate::shell_name::{
    SHELL_ARGUMENTS_WITHOUT_SCRIPT_PLACEHOLDER, ShellName, UNKNOWN_SHELL_NAME,
};
pub use crate::syntax_check::SyntaxCheck;
pub use crate::unknown_input::{INPUT_NOT_DECLARED_BY_ACTION, UnknownInput};
pub use crate::unpinned_reference::{
    ACTION_NOT_PINNED_TO_COMMIT, CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
    REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT, UnpinnedReference,
};

pub fn builtin_rule_set() -> Result<RuleSet, InvalidRuleDeclaration> {
    RuleSet::new()
        .with_rule(SyntaxCheck)?
        .with_rule(UnpinnedReference)?
        .with_rule(CronSchedule)?
        .with_rule(ShellName)?
        .with_rule(UnknownInput)?
        .with_rule(ExecutableBit)
}
