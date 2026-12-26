mod context;
mod reporter;
mod rule;
mod shared_readings;
mod subject;

pub(crate) use crate::rule_interface::context::LoadRejectionsReportedByRules;
pub(crate) use crate::rule_interface::rule::{
    code_belongs_to_family, code_family_pattern, code_family_prefix_is_valid,
};
pub(crate) use crate::rule_interface::shared_readings::SharedReadings;

pub use crate::rule_interface::context::{
    LoadRejection, Resolution, RuleContext, Scope, ScopeOwner,
};
pub use crate::rule_interface::reporter::{
    ProposedEdit, ProposedFix, Reporter, UnevaluatedRulePlace,
};
pub use crate::rule_interface::rule::{
    GithubReading, Rule, RuleCode, RuleCodeFamily, RuleDefaultState, RuleMetadata,
};
pub use crate::rule_interface::subject::{
    Callee, CalleeAvailability, EffectiveSettings, NotACallSite, NothingInherited, NothingPrecedes,
    Occurrence, Preceding, Subject, SubjectView,
};
