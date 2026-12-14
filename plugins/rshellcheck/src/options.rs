use rshellcheck_core::Severity;
use serde_json::Value;

/// actionlint marks the environment of every step as incompletely known because the runner process
/// inherits further variables, so its ShellCheck preparation always excludes SC2153 and SC2154.
///
/// - the unknown names: [`script_analysis.go`, line 132][unknown-names]
/// - the excluded codes: [`preparation.jq`, line 25][excluded-codes]
///
/// [unknown-names]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/executor/composites/script_analysis.go#L132
/// [excluded-codes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/bundledproviders/shellcheck/preparation.jq#L25
const DEFAULT_EXCLUDED_CODES: &[i64] = &[1091, 2194, 2050, 2157, 2043, 2153, 2154];

const EXCLUDE: &str = "exclude";

const SEVERITY: &str = "severity";

const SEVERITY_NAMES: [(&str, Severity); 4] = [
    ("error", Severity::ErrorC),
    ("warning", Severity::WarningC),
    ("info", Severity::InfoC),
    ("style", Severity::StyleC),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Options {
    pub excluded_codes: Vec<i64>,
    pub minimum_severity: Severity,
}

pub(crate) fn parse_options(text: &str) -> Result<Options, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("the options of rshellcheck are no JSON object: {error}"))?;
    let Value::Object(entries) = value else {
        return Err("the options of rshellcheck are no JSON object".to_owned());
    };
    let mut options = Options {
        excluded_codes: DEFAULT_EXCLUDED_CODES.to_vec(),
        minimum_severity: Severity::StyleC,
    };
    for (key, value) in &entries {
        match key.as_str() {
            EXCLUDE => options.excluded_codes.extend(excluded_codes(value)?),
            SEVERITY => options.minimum_severity = minimum_severity(value)?,
            unknown => {
                return Err(format!(
                    "rshellcheck has no option \"{unknown}\". Its options are \"{EXCLUDE}\" and \"{SEVERITY}\""
                ));
            }
        }
    }
    Ok(options)
}

fn excluded_codes(value: &Value) -> Result<Vec<i64>, String> {
    let not_a_code = |shown: &Value| {
        format!(
            "option \"{EXCLUDE}\" takes a list of ShellCheck codes such as \"SC2086\", and {shown} is none"
        )
    };
    let Value::Array(items) = value else {
        return Err(not_a_code(value));
    };
    items
        .iter()
        .map(|item| {
            item.as_str()
                .and_then(|text| text.strip_prefix("SC"))
                .filter(|digits| {
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
                })
                .and_then(|digits| digits.parse::<i64>().ok())
                .ok_or_else(|| not_a_code(item))
        })
        .collect()
}

fn minimum_severity(value: &Value) -> Result<Severity, String> {
    value
        .as_str()
        .and_then(|name| {
            SEVERITY_NAMES
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, severity)| *severity)
        })
        .ok_or_else(|| {
            format!("option \"{SEVERITY}\" takes \"error\", \"warning\", \"info\" or \"style\", and {value} is none")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_options_keep_the_default_exclusions_and_every_severity() {
        similar_asserts::assert_eq!(
            actual: parse_options("{}"),
            expected: Ok(Options {
                excluded_codes: DEFAULT_EXCLUDED_CODES.to_vec(),
                minimum_severity: Severity::StyleC,
            })
        );
    }

    #[test]
    fn excluded_codes_add_to_the_defaults_and_the_severity_sets_the_minimum() {
        let mut excluded_codes = DEFAULT_EXCLUDED_CODES.to_vec();
        excluded_codes.extend([2086, 2164]);
        similar_asserts::assert_eq!(
            actual: parse_options(r#"{"exclude": ["SC2086", "SC2164"], "severity": "warning"}"#),
            expected: Ok(Options {
                excluded_codes,
                minimum_severity: Severity::WarningC,
            })
        );
    }

    #[test]
    fn an_unknown_key_or_an_invalid_value_fails_with_a_message_that_names_it() {
        let cases = [
            (
                r#"{"exclude": ["SC2086"], "shell": "bash"}"#,
                r#"rshellcheck has no option "shell". Its options are "exclude" and "severity""#,
            ),
            (
                r#"{"exclude": ["2086"]}"#,
                r#"option "exclude" takes a list of ShellCheck codes such as "SC2086", and "2086" is none"#,
            ),
            (
                r#"{"exclude": "SC2086"}"#,
                r#"option "exclude" takes a list of ShellCheck codes such as "SC2086", and "SC2086" is none"#,
            ),
            (
                r#"{"severity": "notice"}"#,
                r#"option "severity" takes "error", "warning", "info" or "style", and "notice" is none"#,
            ),
            ("[]", "the options of rshellcheck are no JSON object"),
        ];
        let failures: Vec<(&str, Result<Options, String>)> = cases
            .iter()
            .map(|(text, _)| (*text, parse_options(text)))
            .collect();
        similar_asserts::assert_eq!(
            actual: failures,
            expected: cases
                .iter()
                .map(|(text, message)| (*text, Err((*message).to_owned())))
                .collect::<Vec<_>>()
        );
    }
}
