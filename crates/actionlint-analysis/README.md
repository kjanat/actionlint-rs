# actionlint-analysis

To run your own checks, implement
[`rule_interface::Rule`](src/rule_interface/rule.rs) and add each rule with
`RuleSet::with_rule`. Pass the project and rule set to
[`project_analysis::analyze`](src/project_analysis.rs) to get an
`AnalysisReport`.

Use [`scripts`](src/scripts/mod.rs) to read commands, environment variables and
runner file writes in a step.
