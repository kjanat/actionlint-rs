mod go_code_correspondences;
mod go_rule_correspondences;

use actionlint_analysis::legacy_rule_names::LegacyRuleNames;

pub use self::go_code_correspondences::GO_CODE_CORRESPONDENCES;
pub use self::go_rule_correspondences::GO_RULE_CORRESPONDENCES;

/// The rule ids and the codes of the Go implementation that select rules of
/// [`builtin_rule_set`](crate::builtin_rule_set), of the suppression policy or of the plugin
/// `plugins/rshellcheck`.
pub const GO_RULE_NAMES: LegacyRuleNames = LegacyRuleNames {
    go_rules: GO_RULE_CORRESPONDENCES,
    go_codes: GO_CODE_CORRESPONDENCES,
};
