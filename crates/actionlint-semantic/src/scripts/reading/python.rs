use std::ops::Range;

use ruff_python_ast::Arguments;
use ruff_python_ast::Expr;
use ruff_python_ast::ExprAttribute;
use ruff_python_ast::ExprCall;
use ruff_python_ast::ExprContext;
use ruff_python_ast::ExprSubscript;
use ruff_python_ast::FStringPartRef;
use ruff_python_ast::InterpolatedStringElement;
use ruff_python_ast::Stmt;
use ruff_python_ast::StmtImport;
use ruff_python_ast::StmtImportFrom;
use ruff_python_ast::StringFlags;
use ruff_python_ast::WithItem;
use ruff_python_ast::visitor::Visitor;
use ruff_python_ast::visitor::walk_expr;
use ruff_python_ast::visitor::walk_stmt;
use ruff_text_size::Ranged;
use ruff_text_size::TextRange;

use super::EnvironmentVariableAccess;
use super::RunnerFile;
use super::RunnerFileWriteMode;
use super::ScriptReading;
use super::UnlistedEnvironmentReadForm;
use super::WrittenLiteral;
use super::WrittenText;
use super::runner_files::LiteralEscapes;
use super::runner_files::OpenMode;
use super::runner_files::RunnerFileBinding;
use super::runner_files::RunnerFileBindings;
use super::runner_files::RunnerFileReference;
use super::runner_files::TemplateMaskedScript;
use super::runner_files::bind_opened_file;
use super::runner_files::is_standard_stream;
use super::runner_files::join_literals;
use super::runner_files::known_or_unknown;
use super::runner_files::literal_from_source;
use super::runner_files::names_writing_call;
use super::runner_files::open_mode_of_letters;

pub(crate) fn read(text: &str) -> ScriptReading {
    let script = TemplateMaskedScript::of(text);
    let parsed = ruff_python_parser::parse_module(&script.text);
    let mut reader = PythonReader {
        script: &script,
        reading: ScriptReading::default(),
        os: OsImports::default(),
        bindings: RunnerFileBindings::default(),
        conditional_depth: 0,
    };
    match &parsed {
        Ok(parsed) => {
            for statement in &parsed.syntax().body {
                reader.visit_stmt(statement);
            }
        }
        Err(error) => reader.reading.unlisted(
            UnlistedEnvironmentReadForm::ScriptFailsToParse {
                message: error.error.to_string(),
            },
            byte_range(error.location),
        ),
    }
    reader.reading
}

fn byte_range(range: TextRange) -> Range<usize> {
    range.start().to_usize()..range.end().to_usize()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OsModuleMember {
    Getenv,
    Putenv,
    Unsetenv,
    Environ,
}

impl OsModuleMember {
    /// `getenvb` and `environb` read the environment as bytes on POSIX systems.
    ///
    /// - [Python `os.getenvb`][getenvb]
    ///
    /// [getenvb]: https://docs.python.org/3/library/os.html#os.getenvb
    const ALL: [(&'static str, Self); 6] = [
        ("getenv", Self::Getenv),
        ("getenvb", Self::Getenv),
        ("putenv", Self::Putenv),
        ("unsetenv", Self::Unsetenv),
        ("environ", Self::Environ),
        ("environb", Self::Environ),
    ];

    fn named(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(member_name, _)| *member_name == name)
            .map(|(_, member)| *member)
    }

    fn access(self) -> Option<EnvironmentVariableAccess> {
        match self {
            Self::Getenv => Some(EnvironmentVariableAccess::Read),
            Self::Putenv | Self::Unsetenv => Some(EnvironmentVariableAccess::Set),
            Self::Environ => None,
        }
    }
}

struct OsImports {
    module_names: Vec<String>,
    members: Vec<(String, OsModuleMember)>,
}

impl Default for OsImports {
    fn default() -> Self {
        Self {
            module_names: vec!["os".to_owned()],
            members: Vec::new(),
        }
    }
}

struct PythonReader<'script> {
    script: &'script TemplateMaskedScript,
    reading: ScriptReading,
    os: OsImports,
    bindings: RunnerFileBindings,
    conditional_depth: usize,
}

struct LiteralName {
    value: String,
    content_range: Range<usize>,
    written_as_is: bool,
}

impl<'script> PythonReader<'script> {
    fn runs_on_every_run(&self) -> bool {
        self.conditional_depth == 0
    }

    fn os_member(&self, expression: &Expr) -> Option<OsModuleMember> {
        if let Expr::Attribute(attribute) = expression {
            let Expr::Name(module) = &*attribute.value else {
                return None;
            };
            if !self.os.module_names.iter().any(|name| *name == module.id) {
                return None;
            }
            return OsModuleMember::named(attribute.attr.as_str());
        }
        let Expr::Name(name) = expression else {
            return None;
        };
        self.os
            .members
            .iter()
            .rev()
            .find(|(local_name, _)| *local_name == name.id)
            .map(|(_, member)| *member)
    }

    fn literal_name(&self, expression: &Expr) -> Option<LiteralName> {
        if self.script.holds_template(&byte_range(expression.range())) {
            return None;
        }
        let (value, part_range, opener, closer) = if let Expr::StringLiteral(literal) = expression {
            let [part] = literal.value.as_slice() else {
                return None;
            };
            (
                part.value.to_string(),
                part.range,
                part.flags.opener_len(),
                part.flags.closer_len(),
            )
        } else if let Expr::BytesLiteral(literal) = expression {
            let [part] = literal.value.as_slice() else {
                return None;
            };
            (
                String::from_utf8(part.value.to_vec()).ok()?,
                part.range,
                part.flags.opener_len(),
                part.flags.closer_len(),
            )
        } else {
            return None;
        };
        let content_range =
            (part_range.start() + opener).to_usize()..(part_range.end() - closer).to_usize();
        let written_as_is = self.script.text.get(content_range.clone()) == Some(value.as_str());
        Some(LiteralName {
            value,
            content_range,
            written_as_is,
        })
    }

    fn mention(&mut self, name: &LiteralName, access: EnvironmentVariableAccess) {
        let access = match (name.written_as_is, access) {
            (true, access) => access,
            (false, EnvironmentVariableAccess::Read) => {
                EnvironmentVariableAccess::ReadWithEscapedSpelling
            }
            (false, _) => EnvironmentVariableAccess::OtherForm,
        };
        self.reading
            .mention(&name.value, name.content_range.clone(), access);
    }

    fn mention_first_argument(
        &mut self,
        arguments: &'script Arguments,
        access: EnvironmentVariableAccess,
    ) {
        let Some(first) = arguments.args.first() else {
            self.reading.unlisted(
                UnlistedEnvironmentReadForm::ComputedName,
                byte_range(arguments.range()),
            );
            return;
        };
        match self.literal_name(first) {
            Some(name) => self.mention(&name, access),
            None => {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::ComputedName,
                    byte_range(first.range()),
                );
                self.visit_expr(first);
            }
        }
        for argument in arguments.args.iter().skip(1) {
            self.visit_expr(argument);
        }
        for keyword in &arguments.keywords {
            self.visit_expr(&keyword.value);
        }
    }

    /// The runner file whose path the expression reads from the environment by its literal name.
    fn look_up_runner_file(&self, expression: &Expr) -> Option<RunnerFile> {
        let name = if let Expr::Subscript(subscript) = expression {
            if self.os_member(&subscript.value) != Some(OsModuleMember::Environ) {
                return None;
            }
            self.literal_name(&subscript.slice)?
        } else if let Expr::Call(call) = expression {
            let reads = self.os_member(&call.func) == Some(OsModuleMember::Getenv)
                || matches!(
                    &*call.func,
                    Expr::Attribute(attribute)
                        if attribute.attr.as_str() == "get"
                            && self.os_member(&attribute.value) == Some(OsModuleMember::Environ)
                );
            if !reads {
                return None;
            }
            self.literal_name(call.arguments.args.first()?)?
        } else {
            return None;
        };
        RunnerFile::named(&name.value)
    }

    fn runner_file_reference(&self, expression: &Expr) -> Option<RunnerFileBinding> {
        if let Expr::Name(name) = expression {
            return self.bindings.lookup(name.id.as_str());
        }
        Some(RunnerFileBinding {
            reference: RunnerFileReference::Path(self.look_up_runner_file(expression)?),
            bound_under_a_condition: false,
        })
    }

    fn literal_text(&self, expression: &Expr) -> WrittenText {
        if self.script.holds_template(&byte_range(expression.range())) {
            return WrittenText::Unknown;
        }
        if let Expr::StringLiteral(literal) = expression {
            let value = literal.value.to_str();
            let from_source = match literal.value.as_slice() {
                [part] => {
                    let range = byte_range(part.range());
                    let escapes = if part.flags.prefix().is_raw() {
                        LiteralEscapes::Kept
                    } else {
                        LiteralEscapes::Backslash
                    };
                    literal_from_source(
                        &self.script.text,
                        range.start + part.flags.opener_len().to_usize()
                            ..range.end - part.flags.closer_len().to_usize(),
                        escapes,
                    )
                }
                _ => None,
            };
            return WrittenText::Literal(
                from_source
                    .filter(|literal| literal.text() == value)
                    .unwrap_or_else(|| WrittenLiteral::decoded(value)),
            );
        }
        if let Expr::BytesLiteral(literal) = expression {
            return String::from_utf8(literal.value.bytes().collect())
                .map_or(WrittenText::Unknown, |text| {
                    WrittenText::Literal(WrittenLiteral::decoded(text))
                });
        }
        let Expr::FString(formatted) = expression else {
            return WrittenText::Unknown;
        };
        let mut text = String::new();
        for part in formatted.value.iter() {
            match part {
                FStringPartRef::Literal(literal) => text.push_str(&literal.value),
                FStringPartRef::FString(f_string) => {
                    for element in &f_string.elements {
                        match element {
                            InterpolatedStringElement::Literal(literal) => {
                                text.push_str(&literal.value);
                            }
                            InterpolatedStringElement::Interpolation(_) => {
                                return WrittenText::Unknown;
                            }
                        }
                    }
                }
            }
        }
        WrittenText::Literal(WrittenLiteral::decoded(text))
    }

    /// The runner file that an `open` call opens, its mode, and whether the reader knows the
    /// text written through it.
    fn opened_file(&self, call: &ExprCall) -> Option<(RunnerFile, OpenMode, bool)> {
        let Expr::Name(function) = &*call.func else {
            return None;
        };
        if function.id.as_str() != "open" {
            return None;
        }
        let path = self.runner_file_reference(call.arguments.args.first()?)?;
        let RunnerFileReference::Path(file) = path.reference else {
            return None;
        };
        let mode = call
            .arguments
            .keywords
            .iter()
            .find(|keyword| {
                keyword
                    .arg
                    .as_ref()
                    .is_some_and(|name| name.as_str() == "mode")
            })
            .map(|keyword| &keyword.value)
            .or_else(|| call.arguments.args.get(1));
        let mode = match mode.map(|mode| self.literal_text(mode)) {
            None => OpenMode::ReadOnly,
            Some(WrittenText::Literal(letters)) => open_mode_of_letters(&letters),
            Some(WrittenText::Unknown) => OpenMode::UnknownWrites,
        };
        Some((
            file,
            mode,
            self.runs_on_every_run() && !path.bound_under_a_condition,
        ))
    }

    fn bind_open_call(&mut self, handle: &str, call: &ExprCall) -> bool {
        let Some((file, mode, known)) = self.opened_file(call) else {
            return false;
        };
        bind_opened_file(
            &mut self.reading,
            &mut self.bindings,
            handle,
            file,
            mode,
            known,
            byte_range(call.func.range()),
        );
        true
    }

    fn read_with_item(&mut self, item: &'script WithItem) {
        self.visit_expr(&item.context_expr);
        let Some(Expr::Name(handle)) = item.optional_vars.as_deref() else {
            return;
        };
        let bound = if let Expr::Call(call) = &item.context_expr {
            self.bind_open_call(handle.id.as_str(), call)
        } else {
            false
        };
        if !bound {
            self.bindings.unbind(handle.id.as_str());
        }
    }

    fn read_assignment(&mut self, target: &str, value: &'script Expr) {
        self.visit_expr(value);
        if let Expr::Call(call) = value
            && self.bind_open_call(target, call)
        {
            return;
        }
        match self.runner_file_reference(value) {
            Some(binding) => self.bindings.bind(
                target,
                RunnerFileBinding {
                    bound_under_a_condition: binding.bound_under_a_condition
                        || !self.runs_on_every_run(),
                    ..binding
                },
            ),
            None => self.bindings.unbind(target),
        }
    }

    fn read_import(&mut self, import: &StmtImport) {
        for alias in &import.names {
            if alias.name.as_str() == "os"
                && let Some(local) = &alias.asname
            {
                self.os.module_names.push(local.as_str().to_owned());
            }
        }
    }

    fn read_import_from(&mut self, import: &StmtImportFrom) {
        let from_os = import.level == 0
            && import
                .module
                .as_ref()
                .is_some_and(|module| module.as_str() == "os");
        if !from_os {
            return;
        }
        for alias in &import.names {
            if alias.name.as_str() == "*" {
                self.os.members.extend(
                    OsModuleMember::ALL
                        .iter()
                        .map(|(name, member)| ((*name).to_owned(), *member)),
                );
                continue;
            }
            if let Some(member) = OsModuleMember::named(alias.name.as_str()) {
                let local = alias.asname.as_ref().unwrap_or(&alias.name);
                self.os.members.push((local.as_str().to_owned(), member));
            }
        }
    }

    fn read_subscript(&mut self, subscript: &'script ExprSubscript) -> bool {
        if self.os_member(&subscript.value) != Some(OsModuleMember::Environ) {
            return false;
        }
        match self.literal_name(&subscript.slice) {
            Some(name) => {
                let access = match subscript.ctx {
                    ExprContext::Store | ExprContext::Del => EnvironmentVariableAccess::Set,
                    ExprContext::Load | ExprContext::Invalid => EnvironmentVariableAccess::Read,
                };
                self.mention(&name, access);
            }
            None => {
                let start = subscript.value.range().start().to_usize();
                let opening = self.script.text[subscript.value.range().end().to_usize()..]
                    .find('[')
                    .map_or(subscript.slice.range().start().to_usize(), |offset| {
                        subscript.value.range().end().to_usize() + offset + 1
                    });
                self.reading
                    .unlisted(UnlistedEnvironmentReadForm::ComputedName, start..opening);
                self.visit_expr(&subscript.slice);
            }
        }
        true
    }

    fn read_environment_call(&mut self, call: &'script ExprCall) -> bool {
        if let Expr::Name(function) = &*call.func
            && matches!(function.id.as_str(), "eval" | "exec")
        {
            self.reading.unlisted(
                UnlistedEnvironmentReadForm::EvaluatedCode,
                byte_range(function.range),
            );
            self.visit_arguments(&call.arguments);
            return true;
        }
        if let Some(access) = self.os_member(&call.func).and_then(OsModuleMember::access) {
            self.mention_first_argument(&call.arguments, access);
            return true;
        }
        if let Expr::Attribute(ExprAttribute { value, attr, .. }) = &*call.func
            && self.os_member(value) == Some(OsModuleMember::Environ)
        {
            let access = match attr.as_str() {
                "get" => EnvironmentVariableAccess::Read,
                "setdefault" | "pop" => EnvironmentVariableAccess::Set,
                _ => return false,
            };
            self.mention_first_argument(&call.arguments, access);
            return true;
        }
        false
    }

    fn print_call(&mut self, call: &'script ExprCall) {
        let mut separator = WrittenText::Literal(WrittenLiteral::decoded(" "));
        let mut end = WrittenText::Literal(WrittenLiteral::decoded("\n"));
        let mut destination = Some(None);
        for keyword in &call.arguments.keywords {
            match keyword.arg.as_ref().map(|name| name.as_str()) {
                Some("sep") => separator = self.literal_text(&keyword.value),
                Some("end") => end = self.literal_text(&keyword.value),
                Some("file") => {
                    destination = if self.names_standard_output(&keyword.value) {
                        Some(None)
                    } else {
                        match self.runner_file_reference(&keyword.value) {
                            Some(
                                binding @ RunnerFileBinding {
                                    reference: RunnerFileReference::OpenHandle(_),
                                    ..
                                },
                            ) => Some(Some(binding)),
                            _ => None,
                        }
                    };
                }
                _ => {}
            }
        }
        let values = call
            .arguments
            .args
            .iter()
            .map(|argument| self.literal_text(argument));
        let text = match (separator, end) {
            (WrittenText::Literal(separator), WrittenText::Literal(end)) => {
                match join_literals(values, &separator) {
                    WrittenText::Literal(mut text) => {
                        text.push(&end);
                        WrittenText::Literal(text)
                    }
                    WrittenText::Unknown => WrittenText::Unknown,
                }
            }
            _ => WrittenText::Unknown,
        };
        let range = match (call.arguments.args.first(), call.arguments.args.last()) {
            (Some(first), Some(last)) => {
                first.range().start().to_usize()..last.range().end().to_usize()
            }
            _ => byte_range(call.func.range()),
        };
        match destination {
            Some(None) => self.reading.print(text, range),
            Some(Some(binding)) => self.reading.write_runner_file(
                binding.reference.file(),
                RunnerFileWriteMode::Append,
                known_or_unknown(
                    text,
                    self.runs_on_every_run() && !binding.bound_under_a_condition,
                ),
                range,
            ),
            None => {}
        }
    }

    fn names_standard_output(&self, expression: &Expr) -> bool {
        matches!(
            expression,
            Expr::Attribute(ExprAttribute { value, attr, .. })
                if attr.as_str() == "stdout"
                    && matches!(&**value, Expr::Name(module) if module.id.as_str() == "sys")
        )
    }

    fn read_output_call(&mut self, call: &'script ExprCall) -> bool {
        if let Expr::Name(function) = &*call.func
            && function.id.as_str() == "print"
        {
            let recorded = self.recorded();
            self.print_call(call);
            return self.recorded() != recorded;
        }
        let Expr::Attribute(method) = &*call.func else {
            return false;
        };
        let first = call.arguments.args.first();
        if method.attr.as_str() == "write" {
            if self.names_standard_output(&method.value) {
                if let Some(first) = first {
                    let text = self.literal_text(first);
                    self.reading.print(text, byte_range(first.range()));
                }
                return true;
            }
            if let Expr::Call(open) = &*method.value
                && let Some((file, mode, known)) = self.opened_file(open)
            {
                let open_range = byte_range(open.range());
                match mode {
                    OpenMode::ReadOnly => {}
                    OpenMode::Write(mode) => {
                        let text =
                            first.map_or(WrittenText::Unknown, |first| self.literal_text(first));
                        self.reading.write_runner_file(
                            file,
                            mode,
                            known_or_unknown(text, known),
                            open_range,
                        );
                    }
                    OpenMode::UnknownWrites => self.reading.write_runner_file(
                        file,
                        RunnerFileWriteMode::Append,
                        WrittenText::Unknown,
                        open_range,
                    ),
                }
                return true;
            }
            if let Some(
                binding @ RunnerFileBinding {
                    reference: RunnerFileReference::OpenHandle(file),
                    ..
                },
            ) = self.runner_file_reference(&method.value)
            {
                let text = first.map_or(WrittenText::Unknown, |first| self.literal_text(first));
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    known_or_unknown(
                        text,
                        self.runs_on_every_run() && !binding.bound_under_a_condition,
                    ),
                    byte_range(method.value.range()),
                );
                return true;
            }
        }
        false
    }

    fn recorded(&self) -> usize {
        self.reading.runner_file_writes.len() + self.reading.standard_output.len()
    }

    /// A call whose name says that it writes, on a runner file or with one as an argument,
    /// writes text the reader cannot know.
    fn read_unmodelled_writing_call(&mut self, call: &'script ExprCall) {
        let (name, name_range, receiver) = if let Expr::Attribute(attribute) = &*call.func {
            (
                attribute.attr.as_str(),
                attribute.attr.range,
                Some(&*attribute.value),
            )
        } else if let Expr::Name(name) = &*call.func {
            (name.id.as_str(), name.range, None)
        } else {
            return;
        };
        if !names_writing_call(name) {
            return;
        }
        if let Some(Expr::Attribute(stream)) = receiver
            && is_standard_stream(stream.attr.as_str())
        {
            return;
        }
        let file = receiver
            .and_then(|receiver| self.runner_file_reference(receiver))
            .or_else(|| {
                call.arguments
                    .args
                    .iter()
                    .chain(call.arguments.keywords.iter().map(|keyword| &keyword.value))
                    .find_map(|argument| self.runner_file_reference(argument))
            });
        if let Some(binding) = file {
            self.reading.write_runner_file(
                binding.reference.file(),
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                byte_range(name_range),
            );
        }
    }
}

impl<'script> Visitor<'script> for PythonReader<'script> {
    fn visit_stmt(&mut self, statement: &'script Stmt) {
        if let Stmt::Import(import) = statement {
            self.read_import(import);
            return;
        }
        if let Stmt::ImportFrom(import) = statement {
            self.read_import_from(import);
            return;
        }
        if let Stmt::Assign(assignment) = statement {
            for target in &assignment.targets {
                self.visit_expr(target);
            }
            if let [Expr::Name(target)] = assignment.targets.as_slice() {
                self.read_assignment(target.id.as_str(), &assignment.value);
            } else {
                self.visit_expr(&assignment.value);
            }
            return;
        }
        if let Stmt::With(with) = statement {
            for item in &with.items {
                self.read_with_item(item);
            }
            for statement in &with.body {
                self.visit_stmt(statement);
            }
            return;
        }
        let runs_some_times = matches!(
            statement,
            Stmt::FunctionDef(_)
                | Stmt::ClassDef(_)
                | Stmt::If(_)
                | Stmt::For(_)
                | Stmt::While(_)
                | Stmt::Try(_)
                | Stmt::Match(_)
        );
        self.conditional_depth += usize::from(runs_some_times);
        walk_stmt(self, statement);
        self.conditional_depth -= usize::from(runs_some_times);
    }

    fn visit_expr(&mut self, expression: &'script Expr) {
        if let Expr::Call(call) = expression {
            if self.read_environment_call(call) {
                return;
            }
            let recorded = self.recorded();
            let wrote = self.read_output_call(call);
            walk_expr(self, expression);
            if !wrote && self.recorded() == recorded {
                self.read_unmodelled_writing_call(call);
            }
            return;
        }
        if let Expr::Subscript(subscript) = expression
            && self.read_subscript(subscript)
        {
            return;
        }
        if matches!(expression, Expr::Attribute(_) | Expr::Name(_))
            && let Some(member) = self.os_member(expression)
        {
            let form = if member == OsModuleMember::Environ {
                UnlistedEnvironmentReadForm::WholeEnvironment
            } else {
                UnlistedEnvironmentReadForm::ComputedName
            };
            self.reading.unlisted(form, byte_range(expression.range()));
            return;
        }
        let runs_some_times = matches!(
            expression,
            Expr::Lambda(_)
                | Expr::If(_)
                | Expr::BoolOp(_)
                | Expr::ListComp(_)
                | Expr::SetComp(_)
                | Expr::DictComp(_)
                | Expr::Generator(_)
        );
        self.conditional_depth += usize::from(runs_some_times);
        walk_expr(self, expression);
        self.conditional_depth -= usize::from(runs_some_times);
    }
}
