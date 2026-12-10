use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_glob_matching::{FilterPatternList, FilterPatternPolarity};
use actionlint_project_model::{
    DeclaredWorkflowName, DocumentRole, WorkflowNameCoverage, WorkflowNameDeclaration,
    WorkflowNameInventory,
};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowFile,
};
use actionlint_workflow_model::{
    ParsedFilterPattern, TriggerConfiguration, TriggerEvent, TriggerEventName, TriggerFilterKind,
    TriggerFilterPattern, Workflow,
};

pub struct WorkflowRunNames;

pub const WORKFLOW_PATTERN_MATCHES_NO_WORKFLOW: RuleCode = RuleCode {
    name: "workflow-pattern-matches-no-workflow",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const WORKFLOW_PATTERNS_EXCLUDE_EVERY_WORKFLOW: RuleCode = RuleCode {
    name: "workflow-patterns-exclude-every-workflow",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for WorkflowRunNames {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-run-names",
        description: "Report workflow_run patterns that select no workflow of the repository by name",
        codes: &[
            &WORKFLOW_PATTERN_MATCHES_NO_WORKFLOW,
            &WORKFLOW_PATTERNS_EXCLUDE_EVERY_WORKFLOW,
        ],
        code_families: &[],
    };

    /// The Go implementation reports both cases against the names of the repository workflows.
    ///
    /// - A pattern without a match: [`workflow-run-names.go`, line 78][missing]
    /// - Exclusions that leave no workflow: [`workflow-run-names.go`, line 82][excluded]
    /// - The names: [`index.go`, lines 227 to 238][names]
    ///
    /// [missing]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/workflow-run-names.go#L78
    /// [excluded]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/workflow-run-names.go#L82
    /// [names]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/nameindex/index.go#L227-L238
    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        if context.scope().document.role() != DocumentRole::WorkflowInWorkflowsDirectory {
            return;
        }
        let patterns = workflow_run_patterns(subject);
        let Some(first) = patterns.first() else {
            return;
        };
        let names = match workflow_names(context.project().workflow_name_inventory()) {
            Ok(names) => names,
            Err(reason) => {
                report.report_skipped_analysis(
                    first.text.span,
                    format!("cannot check the workflow_run patterns, and {reason}"),
                );
                return;
            }
        };
        let mut parsed = Vec::new();
        let mut every_pattern_parsed = true;
        let mut some_pattern_matches_nothing = false;
        for pattern in &patterns {
            let ParsedFilterPattern::Parsed(filter) = &pattern.pattern else {
                every_pattern_parsed = false;
                continue;
            };
            parsed.push(filter.clone());
            if filter.polarity() == FilterPatternPolarity::Exclusion
                || names.iter().any(|name| filter.matches(name))
            {
                continue;
            }
            some_pattern_matches_nothing = true;
            report.report(
                &WORKFLOW_PATTERN_MATCHES_NO_WORKFLOW,
                pattern.text.span,
                DiagnosticWording::stating(format!(
                    "the workflow_run pattern \"{}\" matches no workflow name, and GitHub never starts this workflow for it",
                    pattern.text.value
                ))
                .with_help(
                    "use the name of an existing workflow or a pattern that matches one, and leave out its file name",
                ),
            );
        }
        if !every_pattern_parsed || some_pattern_matches_nothing {
            return;
        }
        let list = FilterPatternList::new(parsed);
        let some_name_matched = names.iter().any(|name| {
            list.patterns().iter().any(|pattern| {
                pattern.polarity() == FilterPatternPolarity::Inclusion && pattern.matches(name)
            })
        });
        if some_name_matched && !names.iter().any(|name| list.selects(name)) {
            report.report(
                &WORKFLOW_PATTERNS_EXCLUDE_EVERY_WORKFLOW,
                first.text.span,
                DiagnosticWording::stating(
                    "the workflow_run patterns exclude every workflow they include, and GitHub never starts this workflow from them",
                )
                .with_help("remove the exclusion, or include a workflow that it leaves"),
            );
        }
    }
}

fn workflow_run_patterns(workflow: &Workflow) -> Vec<&TriggerFilterPattern> {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .filter(|trigger| trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowRun))
        .filter_map(|trigger| match &trigger.configuration {
            TriggerConfiguration::Webhook(configuration) => Some(configuration),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowCall(_)
            | TriggerConfiguration::WorkflowDispatch(_)
            | TriggerConfiguration::RepositoryDispatch(_) => None,
        })
        .flat_map(|configuration| &configuration.filters)
        .filter(|filter| filter.kind.value == TriggerFilterKind::Workflows)
        .flat_map(|filter| &filter.patterns)
        .collect()
}

fn workflow_names(inventory: &WorkflowNameInventory) -> Result<Vec<String>, String> {
    let (entries, coverage) = match inventory {
        WorkflowNameInventory::Read { entries, coverage } => (entries, *coverage),
        WorkflowNameInventory::NotRead => {
            return Err("the check did not read the workflows directory".to_owned());
        }
        WorkflowNameInventory::DirectoryUnreadable { detail } => {
            return Err(format!(
                "the workflows directory could not be read: {detail}"
            ));
        }
    };
    if coverage == WorkflowNameCoverage::SuppliedFilesOnly {
        return Err(
            "the names of workflow files outside the supplied files are unknown".to_owned(),
        );
    }
    let mut names = Vec::new();
    let mut undetermined = Vec::new();
    for entry in entries {
        let path = &entry.repository_path;
        match &entry.declaration {
            WorkflowNameDeclaration::Read {
                name: DeclaredWorkflowName::Literal { value, .. },
                ..
            } => names.push(value.clone()),
            WorkflowNameDeclaration::Read {
                name: DeclaredWorkflowName::WithoutName,
                ..
            } => names.push(path.clone()),
            WorkflowNameDeclaration::Read {
                name: DeclaredWorkflowName::NotParsed,
                ..
            } => undetermined.push(format!("the check could not parse \"{path}\"")),
            WorkflowNameDeclaration::FileUnreadable { detail } => {
                undetermined.push(format!("\"{path}\" could not be read: {detail}"));
            }
        }
    }
    if undetermined.is_empty() {
        Ok(names)
    } else {
        Err(undetermined.join(", "))
    }
}
