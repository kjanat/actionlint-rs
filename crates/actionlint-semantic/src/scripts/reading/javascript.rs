use std::ops::Range;

use oxc_allocator::Allocator;
use oxc_ast::ast::Argument;
use oxc_ast::ast::ArrowFunctionExpression;
use oxc_ast::ast::AssignmentExpression;
use oxc_ast::ast::AssignmentTarget;
use oxc_ast::ast::BindingPattern;
use oxc_ast::ast::CallExpression;
use oxc_ast::ast::Class;
use oxc_ast::ast::ComputedMemberExpression;
use oxc_ast::ast::ConditionalExpression;
use oxc_ast::ast::DoWhileStatement;
use oxc_ast::ast::Expression;
use oxc_ast::ast::ForInStatement;
use oxc_ast::ast::ForOfStatement;
use oxc_ast::ast::ForStatement;
use oxc_ast::ast::Function;
use oxc_ast::ast::IfStatement;
use oxc_ast::ast::LogicalExpression;
use oxc_ast::ast::NewExpression;
use oxc_ast::ast::ObjectExpression;
use oxc_ast::ast::ObjectPropertyKind;
use oxc_ast::ast::PropertyKey;
use oxc_ast::ast::StaticMemberExpression;
use oxc_ast::ast::StringLiteral;
use oxc_ast::ast::SwitchStatement;
use oxc_ast::ast::TryStatement;
use oxc_ast::ast::UnaryExpression;
use oxc_ast::ast::UnaryOperator;
use oxc_ast::ast::VariableDeclarator;
use oxc_ast::ast::WhileStatement;
use oxc_ast_visit::Visit;
use oxc_ast_visit::walk;
use oxc_parser::Parser;
use oxc_span::GetSpan;
use oxc_span::SourceType;
use oxc_span::Span;
use oxc_syntax::scope::ScopeFlags;

use super::EnvironmentVariableAccess;
use super::RunnerFile;
use super::RunnerFileWriteMode;
use super::ScriptReading;
use super::UnlistedEnvironmentReadForm;
use super::WrittenLiteral;
use super::WrittenText;
use super::runner_files::LiteralEscapes;
use super::runner_files::RunnerFileBinding;
use super::runner_files::RunnerFileBindings;
use super::runner_files::RunnerFileReference;
use super::runner_files::TemplateMaskedScript;
use super::runner_files::is_standard_stream;
use super::runner_files::join_literals;
use super::runner_files::known_or_unknown;
use super::runner_files::literal_from_source;
use super::runner_files::names_writing_call;
use super::runner_files::with_newline;

/// The reader parses JavaScript as TypeScript, which Deno and Bun run as written.
pub(crate) fn read(text: &str) -> ScriptReading {
    let script = TemplateMaskedScript::of(text);
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &script.text, SourceType::ts().with_module(true)).parse();
    let mut reader = JavaScriptReader {
        script: &script,
        reading: ScriptReading::default(),
        bindings: RunnerFileBindings::default(),
        conditional_depth: 0,
    };
    if let Some(error) = parsed.diagnostics.errors().next() {
        let range = error.labels.first().map_or(0..text.len(), |label| {
            let start = label.offset() as usize;
            start..start + label.len() as usize
        });
        reader.reading.unlisted(
            UnlistedEnvironmentReadForm::ScriptFailsToParse {
                message: error.message.to_string(),
            },
            range,
        );
        return reader.reading;
    }
    reader.visit_program(&parsed.program);
    reader.reading
}

fn byte_range(span: Span) -> Range<usize> {
    span.start as usize..span.end as usize
}

enum FileWriteCall {
    Appends,
    TruncatesByDefault,
}

/// The options of a Node.js, Deno or Bun file write that change what lands in the file: the
/// encoding, `flag` and `append`.
enum FileWriteOptions {
    KeepText,
    Append(bool),
    Unmodelled,
}

struct JavaScriptReader<'script> {
    script: &'script TemplateMaskedScript,
    reading: ScriptReading,
    bindings: RunnerFileBindings,
    conditional_depth: usize,
}

impl JavaScriptReader<'_> {
    fn runs_on_every_run(&self) -> bool {
        self.conditional_depth == 0
    }

    fn conditionally(&mut self, read: impl FnOnce(&mut Self)) {
        self.conditional_depth += 1;
        read(self);
        self.conditional_depth -= 1;
    }

    /// `process.env` of Node.js and `Bun.env` of Bun.
    fn is_environment_object(expression: &Expression<'_>) -> bool {
        let Expression::StaticMemberExpression(member) = expression.get_inner_expression() else {
            return false;
        };
        member.property.name.as_str() == "env"
            && matches!(
                member.object.get_inner_expression(),
                Expression::Identifier(object)
                    if matches!(object.name.as_str(), "process" | "Bun")
            )
    }

    /// `Deno.env` of Deno, which reads variables through `get` and `set`.
    fn is_deno_environment(expression: &Expression<'_>) -> bool {
        expression
            .get_inner_expression()
            .is_specific_member_access("Deno", "env")
    }

    fn string_literal_name(
        &self,
        literal: &StringLiteral<'_>,
    ) -> Option<(String, Range<usize>, bool)> {
        let range = byte_range(literal.span);
        if self.script.holds_template(&range) {
            return None;
        }
        let value = literal.value.as_str()?.to_owned();
        let content = range.start + 1..range.end - 1;
        let written_as_is = self.script.text.get(content.clone()) == Some(value.as_str());
        Some((value, content, written_as_is))
    }

    fn mention_literal(
        &mut self,
        literal: &StringLiteral<'_>,
        access: EnvironmentVariableAccess,
    ) -> bool {
        let Some((value, content, written_as_is)) = self.string_literal_name(literal) else {
            return false;
        };
        let access = match (written_as_is, access) {
            (true, access) => access,
            (false, EnvironmentVariableAccess::Read) => {
                EnvironmentVariableAccess::ReadWithEscapedSpelling
            }
            (false, _) => EnvironmentVariableAccess::OtherForm,
        };
        self.reading.mention(&value, content, access);
        true
    }

    fn mention_member(
        &mut self,
        member: &Expression<'_>,
        access: EnvironmentVariableAccess,
    ) -> bool {
        let member = member.get_inner_expression();
        if let Expression::StaticMemberExpression(member) = member
            && Self::is_environment_object(&member.object)
        {
            self.reading.mention(
                member.property.name.as_str(),
                byte_range(member.property.span),
                access,
            );
            return true;
        }
        if let Expression::ComputedMemberExpression(member) = member
            && Self::is_environment_object(&member.object)
        {
            self.mention_computed_member(member, access);
            return true;
        }
        false
    }

    fn mention_computed_member(
        &mut self,
        member: &ComputedMemberExpression<'_>,
        access: EnvironmentVariableAccess,
    ) {
        if let Expression::StringLiteral(literal) = member.expression.get_inner_expression()
            && self.mention_literal(literal, access)
        {
            return;
        }
        let start = member.object.span().start as usize;
        let object_end = member.object.span().end as usize;
        let opening = self.script.text[object_end..]
            .find('[')
            .map_or(object_end, |offset| object_end + offset + 1);
        self.reading
            .unlisted(UnlistedEnvironmentReadForm::ComputedName, start..opening);
        self.visit_expression(&member.expression);
    }

    /// The runner file whose path the expression reads from the environment.
    fn look_up_runner_file(&self, expression: &Expression<'_>) -> Option<RunnerFile> {
        let expression = expression.get_inner_expression();
        let name = if let Expression::StaticMemberExpression(member) = expression {
            if !Self::is_environment_object(&member.object) {
                return None;
            }
            member.property.name.as_str().to_owned()
        } else if let Expression::ComputedMemberExpression(member) = expression {
            if !Self::is_environment_object(&member.object) {
                return None;
            }
            let Expression::StringLiteral(literal) = member.expression.get_inner_expression()
            else {
                return None;
            };
            self.string_literal_name(literal)?.0
        } else if let Expression::CallExpression(call) = expression {
            let Expression::StaticMemberExpression(method) = call.callee.get_inner_expression()
            else {
                return None;
            };
            if method.property.name.as_str() != "get" || !Self::is_deno_environment(&method.object)
            {
                return None;
            }
            let Some(Expression::StringLiteral(literal)) = call
                .arguments
                .first()
                .and_then(Argument::as_expression)
                .map(Expression::get_inner_expression)
            else {
                return None;
            };
            self.string_literal_name(literal)?.0
        } else {
            return None;
        };
        RunnerFile::named(&name)
    }

    fn runner_file_reference(&self, expression: &Expression<'_>) -> Option<RunnerFileBinding> {
        if let Expression::Identifier(name) = expression.get_inner_expression() {
            return self.bindings.lookup(name.name.as_str());
        }
        Some(RunnerFileBinding {
            reference: RunnerFileReference::Path(self.look_up_runner_file(expression)?),
            bound_under_a_condition: false,
        })
    }

    fn bind(&mut self, variable: &str, value: Option<&Expression<'_>>) {
        match value.and_then(|value| self.runner_file_reference(value)) {
            Some(binding) => self.bindings.bind(
                variable,
                RunnerFileBinding {
                    bound_under_a_condition: binding.bound_under_a_condition
                        || !self.runs_on_every_run(),
                    ..binding
                },
            ),
            None => self.bindings.unbind(variable),
        }
    }

    fn literal_text(&self, expression: &Expression<'_>) -> WrittenText {
        if self.script.holds_template(&byte_range(expression.span())) {
            return WrittenText::Unknown;
        }
        let expression = expression.get_inner_expression();
        if let Expression::StringLiteral(literal) = expression {
            return literal
                .value
                .as_str()
                .map_or(WrittenText::Unknown, |value| {
                    let inner = literal.span.start as usize + 1
                        ..(literal.span.end as usize).saturating_sub(1);
                    WrittenText::Literal(
                        literal_from_source(&self.script.text, inner, LiteralEscapes::Backslash)
                            .filter(|literal| literal.text() == value)
                            .unwrap_or_else(|| WrittenLiteral::decoded(value)),
                    )
                });
        }
        let Expression::TemplateLiteral(template) = expression else {
            return WrittenText::Unknown;
        };
        if !template.expressions.is_empty() {
            return WrittenText::Unknown;
        }
        let mut text = String::new();
        for quasi in &template.quasis {
            match quasi.value.cooked.and_then(|cooked| cooked.as_str()) {
                Some(cooked) => text.push_str(cooked),
                None => return WrittenText::Unknown,
            }
        }
        WrittenText::Literal(WrittenLiteral::decoded(text))
    }

    fn argument_text(&self, argument: &Argument<'_>) -> WrittenText {
        argument
            .as_expression()
            .map_or(WrittenText::Unknown, |argument| self.literal_text(argument))
    }

    fn arguments_range(arguments: &[Argument<'_>]) -> Option<Range<usize>> {
        Some(arguments.first()?.span().start as usize..arguments.last()?.span().end as usize)
    }

    fn file_write_options(&self, options: &[Argument<'_>]) -> FileWriteOptions {
        let mut append = None;
        for option in options {
            let Some(option) = option.as_expression().map(Expression::get_inner_expression) else {
                return FileWriteOptions::Unmodelled;
            };
            if let Expression::ObjectExpression(object) = option {
                match object_write_options(object) {
                    FileWriteOptions::Unmodelled => return FileWriteOptions::Unmodelled,
                    FileWriteOptions::Append(appends) => append = Some(appends),
                    FileWriteOptions::KeepText => {}
                }
                continue;
            }
            let leaves_the_text_as_written = matches!(
                option,
                Expression::StringLiteral(encoding) if is_utf8(encoding.value.as_str())
            ) || matches!(
                option,
                Expression::FunctionExpression(_) | Expression::ArrowFunctionExpression(_)
            );
            if !leaves_the_text_as_written {
                return FileWriteOptions::Unmodelled;
            }
        }
        append.map_or(FileWriteOptions::KeepText, FileWriteOptions::Append)
    }

    fn file_write_call(callee: &Expression<'_>) -> Option<FileWriteCall> {
        let callee = callee.get_inner_expression();
        let (name, object) = if let Expression::StaticMemberExpression(member) = callee {
            (member.property.name.as_str(), Some(&member.object))
        } else if let Expression::Identifier(name) = callee {
            (name.name.as_str(), None)
        } else {
            return None;
        };
        match name {
            "appendFileSync" | "appendFile" => Some(FileWriteCall::Appends),
            "writeFileSync" | "writeFile" | "writeTextFileSync" | "writeTextFile" => {
                Some(FileWriteCall::TruncatesByDefault)
            }
            "write"
                if object.is_some_and(|object| {
                    matches!(object.get_inner_expression(), Expression::Identifier(bun) if bun.name.as_str() == "Bun")
                }) =>
            {
                Some(FileWriteCall::TruncatesByDefault)
            }
            _ => None,
        }
    }

    fn read_file_write(&mut self, call: &CallExpression<'_>) -> bool {
        let Some(kind) = Self::file_write_call(&call.callee) else {
            return false;
        };
        let (Some(path), Some(content)) = (
            call.arguments.first().and_then(Argument::as_expression),
            call.arguments.get(1),
        ) else {
            return false;
        };
        let Some(binding) = self.runner_file_reference(path) else {
            return false;
        };
        let RunnerFileReference::Path(file) = binding.reference else {
            return false;
        };
        let known = self.runs_on_every_run() && !binding.bound_under_a_condition;
        let destination = byte_range(path.span());
        let mode = match (self.file_write_options(&call.arguments[2..]), kind) {
            (FileWriteOptions::Unmodelled, _) => {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    destination,
                );
                return true;
            }
            (FileWriteOptions::Append(true), _)
            | (FileWriteOptions::KeepText, FileWriteCall::Appends) => RunnerFileWriteMode::Append,
            (FileWriteOptions::Append(false), _)
            | (FileWriteOptions::KeepText, FileWriteCall::TruncatesByDefault) => {
                RunnerFileWriteMode::Truncate
            }
        };
        let text = known_or_unknown(self.argument_text(content), known);
        self.reading
            .write_runner_file(file, mode, text, destination);
        true
    }

    /// Node.js formats `%s`, `%d` and the other placeholders of a first string argument with the
    /// arguments after it.
    ///
    /// - [Node.js `util.format`][format]
    ///
    /// [format]: https://nodejs.org/api/util.html#utilformatformat-args
    fn read_console_output(&mut self, call: &CallExpression<'_>) -> bool {
        let Expression::StaticMemberExpression(method) = call.callee.get_inner_expression() else {
            return false;
        };
        let console = matches!(
            method.object.get_inner_expression(),
            Expression::Identifier(object) if object.name.as_str() == "console"
        );
        if console && matches!(method.property.name.as_str(), "log" | "info" | "debug") {
            let range = Self::arguments_range(&call.arguments)
                .unwrap_or_else(|| byte_range(method.object.span()));
            let formats_its_arguments = call.arguments.len() > 1
                && !matches!(
                    call.arguments.first().map(|first| self.argument_text(first)),
                    Some(WrittenText::Literal(format)) if !format.contains('%')
                );
            let text = if formats_its_arguments {
                WrittenText::Unknown
            } else {
                with_newline(join_literals(
                    call.arguments
                        .iter()
                        .map(|argument| self.argument_text(argument)),
                    " ",
                ))
            };
            self.reading.print(text, range);
            return true;
        }
        let writes_standard_output = method.property.name.as_str() == "write"
            && matches!(
                method.object.get_inner_expression(),
                Expression::StaticMemberExpression(stream)
                    if stream.property.name.as_str() == "stdout"
                        && stream.object.is_specific_id("process")
            );
        if writes_standard_output && let Some(first) = call.arguments.first() {
            let text = self.argument_text(first);
            self.reading.print(text, byte_range(first.span()));
            return true;
        }
        false
    }

    fn read_environment_call(&mut self, call: &CallExpression<'_>) -> bool {
        if call.callee.get_inner_expression().is_specific_id("eval") {
            self.reading.unlisted(
                UnlistedEnvironmentReadForm::EvaluatedCode,
                byte_range(call.callee.span()),
            );
            return false;
        }
        let Expression::StaticMemberExpression(method) = call.callee.get_inner_expression() else {
            return false;
        };
        if !Self::is_deno_environment(&method.object) {
            return false;
        }
        let access = match method.property.name.as_str() {
            "get" | "has" => EnvironmentVariableAccess::Read,
            "set" | "delete" => EnvironmentVariableAccess::Set,
            "toObject" => {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::WholeEnvironment,
                    byte_range(method.span),
                );
                return true;
            }
            _ => return false,
        };
        let first = call.arguments.first();
        let mentioned = matches!(
            first.and_then(Argument::as_expression).map(Expression::get_inner_expression),
            Some(Expression::StringLiteral(literal)) if self.mention_literal(literal, access)
        );
        if !mentioned {
            let range =
                first.map_or_else(|| byte_range(method.span), |first| byte_range(first.span()));
            self.reading
                .unlisted(UnlistedEnvironmentReadForm::ComputedName, range);
        }
        for argument in call.arguments.iter().skip(usize::from(mentioned)) {
            self.visit_argument(argument);
        }
        true
    }

    fn recorded(&self) -> usize {
        self.reading.runner_file_writes.len() + self.reading.standard_output.len()
    }

    /// A call whose name says that it writes, on a runner file or with one as an argument, such
    /// as `fs.copyFileSync(source, process.env.GITHUB_OUTPUT)`.
    fn read_unmodelled_writing_call(&mut self, call: &CallExpression<'_>) {
        let callee = call.callee.get_inner_expression();
        let (name, name_range, receiver) =
            if let Expression::StaticMemberExpression(member) = callee {
                (
                    member.property.name.as_str(),
                    member.property.span,
                    Some(&member.object),
                )
            } else if let Expression::Identifier(name) = callee {
                (name.name.as_str(), name.span, None)
            } else {
                return;
            };
        if !names_writing_call(name) {
            return;
        }
        if let Some(Expression::StaticMemberExpression(stream)) =
            receiver.map(Expression::get_inner_expression)
            && is_standard_stream(stream.property.name.as_str())
        {
            return;
        }
        let file = receiver
            .and_then(|receiver| self.runner_file_reference(receiver))
            .or_else(|| {
                call.arguments
                    .iter()
                    .filter_map(Argument::as_expression)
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

fn is_utf8(encoding: Option<&str>) -> bool {
    encoding
        .is_some_and(|encoding| matches!(encoding.to_ascii_lowercase().as_str(), "utf8" | "utf-8"))
}

fn object_write_options(object: &ObjectExpression<'_>) -> FileWriteOptions {
    object_append_option(object).map_or(FileWriteOptions::Unmodelled, |append| {
        append.map_or(FileWriteOptions::KeepText, FileWriteOptions::Append)
    })
}

fn object_append_option(object: &ObjectExpression<'_>) -> Option<Option<bool>> {
    let mut append = None;
    for property in &object.properties {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            return None;
        };
        let PropertyKey::StaticIdentifier(key) = &property.key else {
            return None;
        };
        let value = property.value.get_inner_expression();
        match key.name.as_str() {
            "flag" => {
                let Expression::StringLiteral(flag) = value else {
                    return None;
                };
                match flag.value.as_str()? {
                    "a" | "a+" | "as" | "as+" => append = Some(true),
                    "w" | "w+" => append = Some(false),
                    _ => return None,
                }
            }
            "append" => {
                let Expression::BooleanLiteral(appends) = value else {
                    return None;
                };
                append = Some(appends.value);
            }
            "encoding" => {
                let Expression::StringLiteral(encoding) = value else {
                    return None;
                };
                if !is_utf8(encoding.value.as_str()) {
                    return None;
                }
            }
            "mode" | "create" => {}
            _ => return None,
        }
    }
    Some(append)
}

impl<'a> Visit<'a> for JavaScriptReader<'_> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.read_environment_call(call) {
            return;
        }
        let recorded = self.recorded();
        let wrote = self.read_console_output(call) || self.read_file_write(call);
        walk::walk_call_expression(self, call);
        if !wrote && self.recorded() == recorded {
            self.read_unmodelled_writing_call(call);
        }
    }

    fn visit_new_expression(&mut self, new: &NewExpression<'a>) {
        if new.callee.get_inner_expression().is_specific_id("Function") {
            self.reading.unlisted(
                UnlistedEnvironmentReadForm::EvaluatedCode,
                new.span.start as usize..new.span.start as usize + "new".len(),
            );
        }
        walk::walk_new_expression(self, new);
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        if Self::is_environment_object(expression) {
            self.reading.unlisted(
                UnlistedEnvironmentReadForm::WholeEnvironment,
                byte_range(expression.span()),
            );
            return;
        }
        walk::walk_expression(self, expression);
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        if Self::is_environment_object(&member.object) {
            self.reading.mention(
                member.property.name.as_str(),
                byte_range(member.property.span),
                EnvironmentVariableAccess::Read,
            );
            return;
        }
        walk::walk_static_member_expression(self, member);
    }

    fn visit_computed_member_expression(&mut self, member: &ComputedMemberExpression<'a>) {
        if Self::is_environment_object(&member.object) {
            self.mention_computed_member(member, EnvironmentVariableAccess::Read);
            return;
        }
        walk::walk_computed_member_expression(self, member);
    }

    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        let assigned_member = if let AssignmentTarget::StaticMemberExpression(member) =
            &assignment.left
            && Self::is_environment_object(&member.object)
        {
            self.reading.mention(
                member.property.name.as_str(),
                byte_range(member.property.span),
                EnvironmentVariableAccess::Set,
            );
            true
        } else if let AssignmentTarget::ComputedMemberExpression(member) = &assignment.left
            && Self::is_environment_object(&member.object)
        {
            self.mention_computed_member(member, EnvironmentVariableAccess::Set);
            true
        } else {
            false
        };
        if assigned_member {
            self.visit_expression(&assignment.right);
            return;
        }
        walk::walk_assignment_expression(self, assignment);
        if let AssignmentTarget::AssignmentTargetIdentifier(variable) = &assignment.left {
            self.bind(variable.name.as_str(), Some(&assignment.right));
        }
    }

    fn visit_unary_expression(&mut self, unary: &UnaryExpression<'a>) {
        if unary.operator == UnaryOperator::Delete
            && self.mention_member(&unary.argument, EnvironmentVariableAccess::Set)
        {
            return;
        }
        walk::walk_unary_expression(self, unary);
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        if let (BindingPattern::ObjectPattern(pattern), Some(init)) =
            (&declarator.id, &declarator.init)
            && Self::is_environment_object(init)
        {
            for property in &pattern.properties {
                if let PropertyKey::StaticIdentifier(key) = &property.key {
                    self.reading.mention(
                        key.name.as_str(),
                        byte_range(key.span),
                        if property.shorthand {
                            EnvironmentVariableAccess::OtherForm
                        } else {
                            EnvironmentVariableAccess::Read
                        },
                    );
                    continue;
                }
                if let PropertyKey::StaticStringLiteral(key) = &property.key
                    && self.mention_literal(key, EnvironmentVariableAccess::Read)
                {
                    continue;
                }
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::ComputedName,
                    byte_range(property.key.span()),
                );
            }
            if let Some(rest) = &pattern.rest {
                self.reading.unlisted(
                    UnlistedEnvironmentReadForm::WholeEnvironment,
                    byte_range(rest.span),
                );
            }
            return;
        }
        walk::walk_variable_declarator(self, declarator);
        if let BindingPattern::BindingIdentifier(variable) = &declarator.id {
            self.bind(variable.name.as_str(), declarator.init.as_ref());
        }
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.conditionally(|reader| walk::walk_function(reader, function, flags));
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.conditionally(|reader| walk::walk_arrow_function_expression(reader, arrow));
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        self.conditionally(|reader| walk::walk_class(reader, class));
    }

    fn visit_if_statement(&mut self, statement: &IfStatement<'a>) {
        self.conditionally(|reader| walk::walk_if_statement(reader, statement));
    }

    fn visit_for_statement(&mut self, statement: &ForStatement<'a>) {
        self.conditionally(|reader| walk::walk_for_statement(reader, statement));
    }

    fn visit_for_in_statement(&mut self, statement: &ForInStatement<'a>) {
        self.conditionally(|reader| walk::walk_for_in_statement(reader, statement));
    }

    fn visit_for_of_statement(&mut self, statement: &ForOfStatement<'a>) {
        self.conditionally(|reader| walk::walk_for_of_statement(reader, statement));
    }

    fn visit_while_statement(&mut self, statement: &WhileStatement<'a>) {
        self.conditionally(|reader| walk::walk_while_statement(reader, statement));
    }

    fn visit_do_while_statement(&mut self, statement: &DoWhileStatement<'a>) {
        self.conditionally(|reader| walk::walk_do_while_statement(reader, statement));
    }

    fn visit_switch_statement(&mut self, statement: &SwitchStatement<'a>) {
        self.conditionally(|reader| walk::walk_switch_statement(reader, statement));
    }

    fn visit_try_statement(&mut self, statement: &TryStatement<'a>) {
        self.conditionally(|reader| walk::walk_try_statement(reader, statement));
    }

    fn visit_logical_expression(&mut self, expression: &LogicalExpression<'a>) {
        self.visit_expression(&expression.left);
        self.conditionally(|reader| reader.visit_expression(&expression.right));
    }

    fn visit_conditional_expression(&mut self, expression: &ConditionalExpression<'a>) {
        self.visit_expression(&expression.test);
        self.conditionally(|reader| {
            reader.visit_expression(&expression.consequent);
            reader.visit_expression(&expression.alternate);
        });
    }
}
