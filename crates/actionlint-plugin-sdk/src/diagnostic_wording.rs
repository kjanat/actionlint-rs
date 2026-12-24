/// The words of a finding: a statement of what is wrong, and an optional help text that says
/// what to do about it or what is valid instead.
///
/// A report shows the two parts apart, so a rule writes each part as its own text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiagnosticWording {
    statement: String,
    help: Option<String>,
}

impl DiagnosticWording {
    pub fn stating(statement: impl Into<String>) -> Self {
        Self {
            statement: statement.into(),
            help: None,
        }
    }

    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn statement(&self) -> &str {
        &self.statement
    }

    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }
}

impl From<String> for DiagnosticWording {
    fn from(statement: String) -> Self {
        Self::stating(statement)
    }
}

impl From<&str> for DiagnosticWording {
    fn from(statement: &str) -> Self {
        Self::stating(statement)
    }
}
