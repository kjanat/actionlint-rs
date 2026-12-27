use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::Location;
use actionlint_project_model::Project;
use actionlint_rule_analysis::project_analysis::analyze;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallLocation {
    pub document: String,
    pub job: Option<String>,
    pub text: String,
}

pub fn call_in_job(document: &str, job: &str, text: &str) -> CallLocation {
    CallLocation {
        document: document.to_owned(),
        job: Some(job.to_owned()),
        text: text.to_owned(),
    }
}

pub fn call_in_action_manifest(document: &str, text: &str) -> CallLocation {
    CallLocation {
        document: document.to_owned(),
        job: None,
        text: text.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingReportedThroughCalls {
    pub document: String,
    pub code: String,
    pub text: String,
    pub statement: String,
    pub help: Option<String>,
    pub reported_through: Vec<CallLocation>,
}

fn identifier_of_the_job_that_holds(project: &Project, location: Location) -> Option<String> {
    project
        .documents()
        .iter()
        .find(|document| document.source().id() == location.source)?
        .workflow()?
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .find(|job| job.span.contains_span(location.span))
        .map(|job| job.id.value.clone())
}

fn call_location(project: &Project, location: Location) -> CallLocation {
    let source = project.source(location.source).unwrap();
    CallLocation {
        document: source.name().to_owned(),
        job: identifier_of_the_job_that_holds(project, location),
        text: source.slice(location.span).unwrap().to_owned(),
    }
}

pub fn findings_reported_through_calls(
    project: &Project,
    rule: &str,
) -> Vec<FindingReportedThroughCalls> {
    let report = analyze(project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            FindingReportedThroughCalls {
                document: source.name().to_owned(),
                code: diagnostic.code().to_string(),
                text: source.slice(diagnostic.origin().span).unwrap().to_owned(),
                statement: diagnostic.message().to_owned(),
                help: diagnostic.help().map(str::to_owned),
                reported_through: diagnostic
                    .reported_through()
                    .iter()
                    .map(|location| call_location(project, *location))
                    .collect(),
            }
        })
        .collect()
}

pub fn places_and_calls(
    findings: &[FindingReportedThroughCalls],
) -> Vec<(&str, &str, &str, Vec<CallLocation>)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.reported_through.clone(),
            )
        })
        .collect()
}
