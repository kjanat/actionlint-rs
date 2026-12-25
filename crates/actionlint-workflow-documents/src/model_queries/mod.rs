mod distinct_raw_values;
mod job_graph;
mod matrix_domains;
mod matrix_filter;
mod runner_knowledge;
mod scheduled_job_runners;
mod static_conditions;

pub use distinct_raw_values::DistinctRawValues;
pub use job_graph::{JobGraph, JobGraphEntry, RejectedNeed, RejectedNeedReason, job_graph_of};
pub use matrix_domains::{
    MatrixDomains, MatrixKeyDomain, MatrixKeyPresence, MatrixKeyValues, matrix_combinations_of,
    matrix_domains_of, raw_values_equal,
};
pub use matrix_filter::{MatrixFilterResult, ValuesOfAMatrixKey, compare_matrix_value_with_filter};
pub use runner_knowledge::{
    GITHUB_HOSTED_RUNNER_LABELS, RunnerHosting, RunnerKnowledge, RunnerOperatingSystem,
    RunnerPlatform, UndeterminedRunnerPlatform, github_hosted_runner_architecture,
    runner_knowledge_of_job, runner_operating_system_of_job,
};
pub use scheduled_job_runners::{
    MatrixCombinationValues, RunnerLabelsOfCombination, ScheduledJobRunner, matrix_key_name,
    scheduled_runners_of_combinations, scheduled_runners_of_job,
};
pub use static_conditions::{
    StaticCondition, calls_a_status_function_that_can_be_true_after_a_skipped_need,
    static_condition, static_condition_with_known_references,
};
