use std::error::Error;
use std::fmt;
use std::time::Duration;

use actionlint_diagnostics::InvalidFix;
use actionlint_diagnostics::InvalidIdentifier;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::RuleNamespace;
use actionlint_semantic::shells::InvalidScriptLanguage;

use crate::declarations::InvalidRuleDeclaration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginCallFailure {
    Trapped {
        trap: String,
        standard_error: String,
    },
    DeadlineExceeded {
        deadline: Duration,
    },
    MemoryLimitExceeded {
        limit_bytes: usize,
    },
    StandardOutput {
        message: String,
    },
    ReturnedError {
        message: String,
    },
}

impl fmt::Display for PluginCallFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Trapped {
                trap,
                standard_error,
            } => match standard_error.trim_end() {
                "" => write!(formatter, "it trapped: {trap}"),
                written => write!(
                    formatter,
                    "it trapped: {trap}. It wrote to standard error: {written}"
                ),
            },
            Self::DeadlineExceeded { deadline } => write!(
                formatter,
                "it ran longer than its deadline of {} ms",
                deadline.as_millis()
            ),
            Self::MemoryLimitExceeded { limit_bytes } => write!(
                formatter,
                "it needed more memory than its limit of {limit_bytes} bytes"
            ),
            Self::StandardOutput { message } => {
                write!(formatter, "cannot write plugin output: {message}")
            }
            Self::ReturnedError { message } => write!(formatter, "it returned an error: {message}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginProtocolViolation {
    UndeclaredCode {
        code: String,
    },
    SeverityForFixedCode {
        code: String,
    },
    FamilyCodeWithoutSeverity {
        code: String,
    },
    SpanOutsideDocument {
        start: u32,
        end: u32,
        document_length: u32,
    },
    InvalidFix(InvalidFix),
}

impl fmt::Display for PluginProtocolViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UndeclaredCode { code } => {
                write!(
                    formatter,
                    "it reported code {code:?}, which it does not declare"
                )
            }
            Self::SeverityForFixedCode { code } => write!(
                formatter,
                "it reported a severity for code {code:?}, which has the default severity it declares"
            ),
            Self::FamilyCodeWithoutSeverity { code } => write!(
                formatter,
                "it reported code {code:?} of a code family without a severity"
            ),
            Self::SpanOutsideDocument {
                start,
                end,
                document_length,
            } => write!(
                formatter,
                "it reported bytes {start}..{end}, which are not a span of characters in the {document_length} bytes of the document"
            ),
            Self::InvalidFix(error) => write!(formatter, "it reported an invalid fix: {error}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginFailureCause {
    Call(PluginCallFailure),
    ProtocolViolation(PluginProtocolViolation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginFailure {
    pub plugin: RuleNamespace,
    pub rule: RuleId,
    pub document: String,
    pub cause: PluginFailureCause,
}

impl fmt::Display for PluginFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "plugin {} failed to check {} with rule {}: ",
            self.plugin, self.document, self.rule
        )?;
        match &self.cause {
            PluginFailureCause::Call(failure) => failure.fmt(formatter),
            PluginFailureCause::ProtocolViolation(violation) => violation.fmt(formatter),
        }
    }
}

impl Error for PluginFailure {}

/// The plugin interface of the host that loads a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostPluginInterface {
    pub package_name: &'static str,
    /// The version that the host instantiates a component with.
    pub working_version: &'static str,
    pub supported_versions: &'static [&'static str],
    /// The version of `actionlint-sdk` that builds a plugin for this host.
    pub plugin_sdk_version: &'static str,
}

impl HostPluginInterface {
    fn package_versions<'version>(
        &self,
        versions: impl IntoIterator<Item = &'version str>,
    ) -> String {
        versions
            .into_iter()
            .map(|version| format!("{}@{version}", self.package_name))
            .collect::<Vec<_>>()
            .join(" and ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginLoadError {
    RuntimeCannotStart {
        detail: String,
    },
    Compilation {
        component: String,
        detail: String,
    },
    UnsupportedInterfaceVersion {
        component: String,
        built_for_versions: Vec<String>,
        host_interface: &'static HostPluginInterface,
    },
    Instantiation {
        component: String,
        host_interface: &'static HostPluginInterface,
        detail: String,
    },
    Description {
        component: String,
        failure: PluginCallFailure,
    },
    InvalidPluginName {
        component: String,
        error: InvalidIdentifier,
    },
    InvalidRuleDeclaration {
        plugin: RuleNamespace,
        error: InvalidRuleDeclaration,
    },
    DuplicatePluginName {
        plugin: RuleNamespace,
    },
    BuiltinRuleId {
        plugin: RuleNamespace,
        rule: RuleId,
    },
    RunScriptRuleWithoutLanguages {
        plugin: RuleNamespace,
        rule: RuleId,
    },
    InvalidScriptLanguage {
        plugin: RuleNamespace,
        rule: RuleId,
        language: String,
        error: InvalidScriptLanguage,
    },
}

impl fmt::Display for PluginLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RuntimeCannotStart { detail } => {
                write!(formatter, "the plugin runtime cannot start: {detail}")
            }
            Self::Compilation { component, detail } => {
                write!(
                    formatter,
                    "plugin component {component} does not compile: {detail}"
                )
            }
            Self::UnsupportedInterfaceVersion {
                component,
                built_for_versions,
                host_interface,
            } => write!(
                formatter,
                "plugin component {component} was built for the plugin interface {built_for}. \
                 This actionlint supports {supported}. Rebuild the plugin with \
                 actionlint-sdk {plugin_sdk_version}.",
                built_for =
                    host_interface.package_versions(built_for_versions.iter().map(String::as_str)),
                supported = host_interface
                    .package_versions(host_interface.supported_versions.iter().copied()),
                plugin_sdk_version = host_interface.plugin_sdk_version,
            ),
            Self::Instantiation {
                component,
                host_interface,
                detail,
            } => write!(
                formatter,
                "plugin component {component} does not instantiate as a {} plugin: {detail}",
                host_interface.package_versions([host_interface.working_version]),
            ),
            Self::Description { component, failure } => write!(
                formatter,
                "plugin component {component} failed to describe its rules: {failure}"
            ),
            Self::InvalidPluginName { component, error } => {
                write!(
                    formatter,
                    "plugin component {component} has an invalid name: {error}"
                )
            }
            Self::InvalidRuleDeclaration { plugin, error } => {
                write!(
                    formatter,
                    "plugin {plugin} declares an invalid rule: {error}"
                )
            }
            Self::DuplicatePluginName { plugin } => {
                write!(formatter, "two plugin components are named {plugin}")
            }
            Self::BuiltinRuleId { plugin, rule } => write!(
                formatter,
                "plugin {plugin} declares rule {rule}, and a built-in rule has that id"
            ),
            Self::RunScriptRuleWithoutLanguages { plugin, rule } => write!(
                formatter,
                "plugin {plugin} declares rule {rule} on run scripts without a script language"
            ),
            Self::InvalidScriptLanguage {
                plugin,
                rule,
                language,
                error,
            } => write!(
                formatter,
                "plugin {plugin} declares rule {rule} with script language {language:?}: {error}"
            ),
        }
    }
}

impl Error for PluginLoadError {}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::InvalidFix;

    use super::*;

    const HOST_INTERFACE: &HostPluginInterface = &HostPluginInterface {
        package_name: "actionlint:plugin",
        working_version: "0.0.0",
        supported_versions: &["0.0.0"],
        plugin_sdk_version: "0.0.7",
    };

    fn namespace() -> RuleNamespace {
        RuleNamespace::new("example").unwrap()
    }

    fn failure(cause: PluginFailureCause) -> String {
        PluginFailure {
            plugin: namespace(),
            rule: RuleId::in_namespace(&namespace(), &RuleId::new("rule").unwrap()),
            document: ".github/workflows/ci.yml".to_owned(),
            cause,
        }
        .to_string()
    }

    #[test]
    fn plugin_failure_names_plugin_document_rule_and_cause() {
        let prefix =
            "plugin example failed to check .github/workflows/ci.yml with rule example:rule: ";
        let cases = [
            (
                PluginFailureCause::Call(PluginCallFailure::Trapped {
                    trap: "wasm trap".to_owned(),
                    standard_error: String::new(),
                }),
                "it trapped: wasm trap",
            ),
            (
                PluginFailureCause::Call(PluginCallFailure::Trapped {
                    trap: "wasm trap".to_owned(),
                    standard_error: concat!("panicked at src/lib.rs:3:5:\n", "no shell\n")
                        .to_owned(),
                }),
                "it trapped: wasm trap. It wrote to standard error: panicked at src/lib.rs:3:5:\nno shell",
            ),
            (
                PluginFailureCause::Call(PluginCallFailure::DeadlineExceeded {
                    deadline: Duration::from_millis(1500),
                }),
                "it ran longer than its deadline of 1500 ms",
            ),
            (
                PluginFailureCause::Call(PluginCallFailure::MemoryLimitExceeded {
                    limit_bytes: 1024,
                }),
                "it needed more memory than its limit of 1024 bytes",
            ),
            (
                PluginFailureCause::Call(PluginCallFailure::StandardOutput {
                    message: "broken pipe".to_owned(),
                }),
                "cannot write plugin output: broken pipe",
            ),
            (
                PluginFailureCause::Call(PluginCallFailure::ReturnedError {
                    message: "refused".to_owned(),
                }),
                "it returned an error: refused",
            ),
            (
                PluginFailureCause::ProtocolViolation(PluginProtocolViolation::UndeclaredCode {
                    code: "other".to_owned(),
                }),
                "it reported code \"other\", which it does not declare",
            ),
            (
                PluginFailureCause::ProtocolViolation(
                    PluginProtocolViolation::SeverityForFixedCode {
                        code: "declared".to_owned(),
                    },
                ),
                "it reported a severity for code \"declared\", which has the default severity it declares",
            ),
            (
                PluginFailureCause::ProtocolViolation(
                    PluginProtocolViolation::FamilyCodeWithoutSeverity {
                        code: "PYI044".to_owned(),
                    },
                ),
                "it reported code \"PYI044\" of a code family without a severity",
            ),
            (
                PluginFailureCause::ProtocolViolation(
                    PluginProtocolViolation::SpanOutsideDocument {
                        start: 1,
                        end: 99,
                        document_length: 10,
                    },
                ),
                "it reported bytes 1..99, which are not a span of characters in the 10 bytes of the document",
            ),
            (
                PluginFailureCause::ProtocolViolation(PluginProtocolViolation::InvalidFix(
                    InvalidFix::NoEdits,
                )),
                "it reported an invalid fix: a fix needs at least one edit",
            ),
        ];
        for (cause, message) in cases {
            similar_asserts::assert_eq!(actual: failure(cause), expected: format!("{prefix}{message}"));
        }
    }

    #[test]
    fn host_error_names_runtime() {
        let error = PluginLoadError::RuntimeCannotStart {
            detail: "no executable memory".to_owned(),
        };
        similar_asserts::assert_eq!(
            actual: error.to_string(),
            expected: "the plugin runtime cannot start: no executable memory"
        );
    }

    #[test]
    fn load_error_names_component_or_plugin() {
        let cases = [
            (
                PluginLoadError::Compilation {
                    component: "a.wasm".to_owned(),
                    detail: "bad magic".to_owned(),
                },
                "plugin component a.wasm does not compile: bad magic".to_owned(),
            ),
            (
                PluginLoadError::UnsupportedInterfaceVersion {
                    component: "a.wasm".to_owned(),
                    built_for_versions: vec!["0.9.0".to_owned(), "1.0.0".to_owned()],
                    host_interface: HOST_INTERFACE,
                },
                "plugin component a.wasm was built for the plugin interface \
                 actionlint:plugin@0.9.0 and actionlint:plugin@1.0.0. This actionlint \
                 supports actionlint:plugin@0.0.0. Rebuild the plugin with \
                 actionlint-sdk 0.0.7."
                    .to_owned(),
            ),
            (
                PluginLoadError::Instantiation {
                    component: "a.wasm".to_owned(),
                    host_interface: HOST_INTERFACE,
                    detail: "missing export".to_owned(),
                },
                "plugin component a.wasm does not instantiate as a actionlint:plugin@0.0.0 plugin: missing export"
                    .to_owned(),
            ),
            (
                PluginLoadError::Description {
                    component: "a.wasm".to_owned(),
                    failure: PluginCallFailure::ReturnedError {
                        message: "no".to_owned(),
                    },
                },
                "plugin component a.wasm failed to describe its rules: it returned an error: no"
                    .to_owned(),
            ),
            (
                PluginLoadError::InvalidPluginName {
                    component: "a.wasm".to_owned(),
                    error: RuleNamespace::new("Bad").unwrap_err(),
                },
                "plugin component a.wasm has an invalid name: \"Bad\" is an invalid rule namespace"
                    .to_owned(),
            ),
            (
                PluginLoadError::InvalidRuleDeclaration {
                    plugin: namespace(),
                    error: InvalidRuleDeclaration::InvalidRuleId(RuleId::new("Bad").unwrap_err()),
                },
                "plugin example declares an invalid rule: \"Bad\" is an invalid rule id".to_owned(),
            ),
            (
                PluginLoadError::DuplicatePluginName {
                    plugin: namespace(),
                },
                "two plugin components are named example".to_owned(),
            ),
            (
                PluginLoadError::BuiltinRuleId {
                    plugin: namespace(),
                    rule: RuleId::new("expression").unwrap(),
                },
                "plugin example declares rule expression, and a built-in rule has that id"
                    .to_owned(),
            ),
            (
                PluginLoadError::RunScriptRuleWithoutLanguages {
                    plugin: namespace(),
                    rule: RuleId::in_namespace(&namespace(), &RuleId::new("scripts").unwrap()),
                },
                "plugin example declares rule example:scripts on run scripts without a script language"
                    .to_owned(),
            ),
            (
                PluginLoadError::InvalidScriptLanguage {
                    plugin: namespace(),
                    rule: RuleId::in_namespace(&namespace(), &RuleId::new("scripts").unwrap()),
                    language: "Bash".to_owned(),
                    error: InvalidScriptLanguage::UnexpectedCharacter('B'),
                },
                "plugin example declares rule example:scripts with script language \"Bash\": a script language name holds U+0042"
                    .to_owned(),
            ),
        ];
        for (error, message) in cases {
            similar_asserts::assert_eq!(actual: error.to_string(), expected: message);
        }
    }
}
