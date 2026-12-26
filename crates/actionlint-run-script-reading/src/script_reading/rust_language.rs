use std::ops::Range;

use proc_macro2::Span;
use syn::Block;
use syn::Expr;
use syn::ExprCall;
use syn::ExprClosure;
use syn::ExprForLoop;
use syn::ExprIf;
use syn::ExprLoop;
use syn::ExprMatch;
use syn::ExprMethodCall;
use syn::ExprPath;
use syn::ExprWhile;
use syn::ImplItemFn;
use syn::ItemFn;
use syn::ItemUse;
use syn::Lit;
use syn::LitStr;
use syn::Local;
use syn::Macro;
use syn::Pat;
use syn::Token;
use syn::TraitItemFn;
use syn::UseTree;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::visit::{self};

use super::EnvironmentVariableAccess;
use super::RunnerFile;
use super::RunnerFileWriteMode;
use super::ScriptReading;
use super::UnlistedEnvironmentReadForm;
use super::WrittenText;
use super::runner_file_bindings::OpenMode;
use super::runner_file_bindings::RunnerFileBinding;
use super::runner_file_bindings::RunnerFileBindings;
use super::runner_file_bindings::RunnerFileReference;
use super::runner_file_bindings::TemplateMaskedScript;
use super::runner_file_bindings::bind_opened_file;
use super::runner_file_bindings::is_a_standard_stream;
use super::runner_file_bindings::known_or_unknown;
use super::runner_file_bindings::names_a_writing_call;
use super::runner_file_bindings::with_newline;

pub(crate) fn read(text: &str) -> ScriptReading {
    let script = TemplateMaskedScript::of(text);
    let mut reader = RustReader {
        script: &script,
        offset_of_the_parsed_text: 0,
        reading: ScriptReading::default(),
        environment: StdEnvImports::default(),
        bindings: RunnerFileBindings::default(),
        conditional_depth: 0,
    };
    match syn::parse_file(&script.text) {
        Ok(file) => reader.visit_file(&file),
        Err(file_error) => {
            let body = format!("{{{}\n}}", script.text);
            match syn::parse_str::<Block>(&body) {
                Ok(block) => {
                    reader.offset_of_the_parsed_text = 1;
                    for statement in &block.stmts {
                        reader.visit_stmt(statement);
                    }
                }
                Err(_) => reader.reading.unlisted(
                    UnlistedEnvironmentReadForm::ScriptFailsToParse {
                        message: file_error.to_string(),
                    },
                    file_error.span().byte_range(),
                ),
            }
        }
    }
    proc_macro2::extra::invalidate_current_thread_spans();
    reader.reading
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StdEnvMember {
    Read,
    Set,
    WholeEnvironment,
}

impl StdEnvMember {
    fn named(name: &str) -> Option<Self> {
        match name {
            "var" | "var_os" => Some(Self::Read),
            "set_var" | "remove_var" => Some(Self::Set),
            "vars" | "vars_os" => Some(Self::WholeEnvironment),
            _ => None,
        }
    }
}

const STD_ENV: [&str; 2] = ["std", "env"];

struct StdEnvImports {
    module_names: Vec<String>,
    members: Vec<(String, StdEnvMember)>,
}

impl Default for StdEnvImports {
    fn default() -> Self {
        Self {
            module_names: vec!["env".to_owned()],
            members: Vec::new(),
        }
    }
}

impl StdEnvImports {
    fn import(&mut self, prefix: &mut Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.import(prefix, &path.tree);
                prefix.pop();
            }
            UseTree::Name(name) => self.import_name(prefix, &name.ident.to_string(), None),
            UseTree::Rename(rename) => self.import_name(
                prefix,
                &rename.ident.to_string(),
                Some(rename.rename.to_string()),
            ),
            UseTree::Glob(_) if *prefix == STD_ENV => {
                for name in ["var", "var_os", "set_var", "remove_var", "vars", "vars_os"] {
                    if let Some(member) = StdEnvMember::named(name) {
                        self.members.push((name.to_owned(), member));
                    }
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.import(prefix, item);
                }
            }
            UseTree::Glob(_) => {}
        }
    }

    fn import_name(&mut self, prefix: &[String], name: &str, rename: Option<String>) {
        let local = rename.unwrap_or_else(|| name.to_owned());
        if prefix == STD_ENV && name == "self" || prefix == ["std"] && name == "env" {
            self.module_names.push(if local == "self" {
                "env".to_owned()
            } else {
                local
            });
        } else if prefix == STD_ENV
            && let Some(member) = StdEnvMember::named(name)
        {
            self.members.push((local, member));
        }
    }

    fn member(&self, path: &syn::Path) -> Option<StdEnvMember> {
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        match segments.as_slice() {
            [name] => self
                .members
                .iter()
                .rev()
                .find(|(local, _)| local == name)
                .map(|(_, member)| *member),
            [module, name] if self.module_names.contains(module) => StdEnvMember::named(name),
            [std, env, name] if [std.as_str(), env.as_str()] == STD_ENV => {
                StdEnvMember::named(name)
            }
            _ => None,
        }
    }
}

struct RustReader<'script> {
    script: &'script TemplateMaskedScript,
    offset_of_the_parsed_text: usize,
    reading: ScriptReading,
    environment: StdEnvImports,
    bindings: RunnerFileBindings,
    conditional_depth: usize,
}

fn path_ends_with(path: &syn::Path, names: &[&str]) -> bool {
    path.segments.len() >= names.len()
        && path
            .segments
            .iter()
            .rev()
            .zip(names.iter().rev())
            .all(|(segment, name)| segment.ident == name)
}

/// The expression under `.unwrap()`, `.expect(…)`, `?`, `&` and parentheses.
fn unwrapped(mut expression: &Expr) -> &Expr {
    loop {
        expression = if let Expr::MethodCall(call) = expression
            && matches!(
                call.method.to_string().as_str(),
                "unwrap" | "expect" | "unwrap_or_default"
            ) {
            &call.receiver
        } else if let Expr::Try(attempt) = expression {
            &attempt.expr
        } else if let Expr::Reference(reference) = expression {
            &reference.expr
        } else if let Expr::Paren(parenthesized) = expression {
            &parenthesized.expr
        } else {
            return expression;
        };
    }
}

fn bool_argument(call: &ExprMethodCall) -> Option<bool> {
    let Expr::Lit(literal) = call.args.first()? else {
        return None;
    };
    let Lit::Bool(value) = &literal.lit else {
        return None;
    };
    Some(value.value)
}

/// The text of a format string without arguments, with `{{` and `}}` read as braces.
fn format_text(format: &LitStr) -> WrittenText {
    let value = format.value();
    let mut text = String::new();
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '{' | '}' if characters.peek() == Some(&character) => {
                characters.next();
                text.push(character);
            }
            '{' | '}' => return WrittenText::Unknown,
            character => text.push(character),
        }
    }
    WrittenText::Literal(text)
}

impl RustReader<'_> {
    fn range(&self, span: Span) -> Range<usize> {
        let range = span.byte_range();
        range.start.saturating_sub(self.offset_of_the_parsed_text)
            ..range.end.saturating_sub(self.offset_of_the_parsed_text)
    }

    fn runs_on_every_run(&self) -> bool {
        self.conditional_depth == 0
    }

    fn conditionally(&mut self, read: impl FnOnce(&mut Self)) {
        self.conditional_depth += 1;
        read(self);
        self.conditional_depth -= 1;
    }

    fn literal_name(&self, expression: &Expr) -> Option<(String, Range<usize>, bool)> {
        let Expr::Lit(literal) = expression else {
            return None;
        };
        let Lit::Str(string) = &literal.lit else {
            return None;
        };
        let range = self.range(string.span());
        if self.script.holds_a_template(&range) {
            return None;
        }
        let source = self.script.text.get(range.clone())?;
        let content = range.start + source.find('"')? + 1..range.start + source.rfind('"')?;
        let value = string.value();
        let written_as_is = self.script.text.get(content.clone()) == Some(value.as_str());
        Some((value, content, written_as_is))
    }

    fn mention_first_argument(&mut self, call: &ExprCall, access: EnvironmentVariableAccess) {
        let Some(first) = call.args.first() else {
            let range = self.range(call.paren_token.span.join());
            self.reading
                .unlisted(UnlistedEnvironmentReadForm::ComputedName, range);
            return;
        };
        match self.literal_name(first) {
            Some((name, content, written_as_is)) => {
                let access = match (written_as_is, access) {
                    (true, access) => access,
                    (false, EnvironmentVariableAccess::Read) => {
                        EnvironmentVariableAccess::ReadWithEscapedSpelling
                    }
                    (false, _) => EnvironmentVariableAccess::OtherForm,
                };
                self.reading.mention(&name, content, access);
            }
            None => {
                let range = self.range(first.span());
                self.reading
                    .unlisted(UnlistedEnvironmentReadForm::ComputedName, range);
                self.visit_expr(first);
            }
        }
        for argument in call.args.iter().skip(1) {
            self.visit_expr(argument);
        }
    }

    fn looked_up_runner_file(&self, expression: &Expr) -> Option<RunnerFile> {
        let Expr::Call(call) = unwrapped(expression) else {
            return None;
        };
        let Expr::Path(function) = &*call.func else {
            return None;
        };
        if self.environment.member(&function.path) != Some(StdEnvMember::Read) {
            return None;
        }
        RunnerFile::named(&self.literal_name(call.args.first()?)?.0)
    }

    fn runner_file_reference(&self, expression: &Expr) -> Option<RunnerFileBinding> {
        if let Expr::Path(path) = unwrapped(expression)
            && let Some(variable) = path.path.get_ident()
        {
            return self.bindings.lookup(&variable.to_string());
        }
        Some(RunnerFileBinding {
            reference: RunnerFileReference::Path(self.looked_up_runner_file(expression)?),
            bound_under_a_condition: false,
        })
    }

    fn runner_file_path(&self, expression: &Expr) -> Option<RunnerFileBinding> {
        self.runner_file_reference(expression)
            .filter(|binding| matches!(binding.reference, RunnerFileReference::Path(_)))
    }

    /// `File::create`, `File::open` and `OpenOptions::new()…open`, with the mode each opens the
    /// file in and the source range of the type that opens it.
    fn opened_file(
        &self,
        expression: &Expr,
    ) -> Option<(RunnerFileBinding, OpenMode, Range<usize>)> {
        let expression = unwrapped(expression);
        if let Expr::Call(call) = expression {
            let Expr::Path(function) = &*call.func else {
                return None;
            };
            let mode = if path_ends_with(&function.path, &["File", "create"]) {
                OpenMode::Write(RunnerFileWriteMode::Truncate)
            } else if path_ends_with(&function.path, &["File", "open"]) {
                OpenMode::ReadOnly
            } else {
                return None;
            };
            let path = self.runner_file_path(call.args.first()?)?;
            let opener = function.path.segments.iter().rev().nth(1)?;
            return Some((path, mode, self.range(opener.ident.span())));
        }
        let Expr::MethodCall(open) = expression else {
            return None;
        };
        if open.method != "open" {
            return None;
        }
        let path = self.runner_file_path(open.args.first()?)?;
        let (mut append, mut truncate, mut write) = (false, false, false);
        let mut receiver = &*open.receiver;
        while let Expr::MethodCall(option) = receiver {
            let enabled = bool_argument(option)?;
            match option.method.to_string().as_str() {
                "append" => append = enabled,
                "truncate" => truncate = enabled,
                "write" => write = enabled,
                "create" | "create_new" | "read" => {}
                _ => return None,
            }
            receiver = &option.receiver;
        }
        let Expr::Call(new) = receiver else {
            return None;
        };
        let Expr::Path(function) = &*new.func else {
            return None;
        };
        if !path_ends_with(&function.path, &["OpenOptions", "new"]) {
            return None;
        }
        let opener = function.path.segments.iter().rev().nth(1)?;
        let mode = if append {
            OpenMode::Write(RunnerFileWriteMode::Append)
        } else if truncate {
            OpenMode::Write(RunnerFileWriteMode::Truncate)
        } else if write {
            OpenMode::UnknownWrites
        } else {
            OpenMode::ReadOnly
        };
        Some((path, mode, self.range(opener.ident.span())))
    }

    fn bind(&mut self, variable: &str, value: &Expr) {
        if let Some((path, mode, range)) = self.opened_file(value) {
            let known = self.runs_on_every_run() && !path.bound_under_a_condition;
            bind_opened_file(
                &mut self.reading,
                &mut self.bindings,
                variable,
                path.reference.file(),
                mode,
                known,
                range,
            );
            return;
        }
        match self.runner_file_reference(value) {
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

    /// `print!` and `println!` print to the standard output, and `write!` and `writeln!` write
    /// to the handle they receive first.
    fn read_formatting_macro(&mut self, name: &str, arguments: &Punctuated<Expr, Token![,]>) {
        let (handle, format) = match name {
            "print" | "println" => (None, arguments.first()),
            "write" | "writeln" => (arguments.first(), arguments.iter().nth(1)),
            _ => return,
        };
        let Some(Expr::Lit(format)) = format else {
            return;
        };
        let Lit::Str(format) = &format.lit else {
            return;
        };
        let range = self.range(format.span());
        let mut text = if self.script.holds_a_template(&range) {
            WrittenText::Unknown
        } else {
            format_text(format)
        };
        if name.ends_with("ln") {
            text = with_newline(text);
        }
        match handle {
            None => self.reading.print(text, range),
            Some(handle) => {
                if let Some(
                    binding @ RunnerFileBinding {
                        reference: RunnerFileReference::OpenHandle(file),
                        ..
                    },
                ) = self.runner_file_reference(handle)
                {
                    let known = self.runs_on_every_run() && !binding.bound_under_a_condition;
                    self.reading.write_runner_file(
                        file,
                        RunnerFileWriteMode::Append,
                        known_or_unknown(text, known),
                        range,
                    );
                }
            }
        }
    }

    fn recorded(&self) -> usize {
        self.reading.runner_file_writes.len() + self.reading.standard_output.len()
    }

    fn write_through_unmodelled_call(
        &mut self,
        name: &syn::Ident,
        receiver: Option<&Expr>,
        arguments: &Punctuated<Expr, Token![,]>,
    ) {
        if !names_a_writing_call(&name.to_string()) {
            return;
        }
        if let Some(Expr::Call(stream)) = receiver.map(unwrapped)
            && let Expr::Path(function) = &*stream.func
            && function
                .path
                .segments
                .last()
                .is_some_and(|segment| is_a_standard_stream(&segment.ident.to_string()))
        {
            return;
        }
        let file = receiver
            .and_then(|receiver| self.runner_file_reference(receiver))
            .or_else(|| {
                arguments
                    .iter()
                    .find_map(|argument| self.runner_file_reference(argument))
            });
        if let Some(binding) = file {
            let range = self.range(name.span());
            self.reading.write_runner_file(
                binding.reference.file(),
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                range,
            );
        }
    }
}

impl<'ast> Visit<'ast> for RustReader<'_> {
    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.environment.import(&mut Vec::new(), &item.tree);
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        if function.sig.ident == "main" {
            visit::visit_item_fn(self, function);
        } else {
            self.conditionally(|reader| visit::visit_item_fn(reader, function));
        }
    }

    fn visit_impl_item_fn(&mut self, function: &'ast ImplItemFn) {
        self.conditionally(|reader| visit::visit_impl_item_fn(reader, function));
    }

    fn visit_trait_item_fn(&mut self, function: &'ast TraitItemFn) {
        self.conditionally(|reader| visit::visit_trait_item_fn(reader, function));
    }

    fn visit_expr_if(&mut self, expression: &'ast ExprIf) {
        self.visit_expr(&expression.cond);
        self.conditionally(|reader| {
            reader.visit_block(&expression.then_branch);
            if let Some((_, otherwise)) = &expression.else_branch {
                reader.visit_expr(otherwise);
            }
        });
    }

    fn visit_expr_while(&mut self, expression: &'ast ExprWhile) {
        self.conditionally(|reader| visit::visit_expr_while(reader, expression));
    }

    fn visit_expr_for_loop(&mut self, expression: &'ast ExprForLoop) {
        self.visit_expr(&expression.expr);
        self.conditionally(|reader| reader.visit_block(&expression.body));
    }

    fn visit_expr_loop(&mut self, expression: &'ast ExprLoop) {
        self.conditionally(|reader| visit::visit_expr_loop(reader, expression));
    }

    fn visit_expr_match(&mut self, expression: &'ast ExprMatch) {
        self.visit_expr(&expression.expr);
        self.conditionally(|reader| {
            for arm in &expression.arms {
                reader.visit_arm(arm);
            }
        });
    }

    fn visit_expr_closure(&mut self, expression: &'ast ExprClosure) {
        self.conditionally(|reader| visit::visit_expr_closure(reader, expression));
    }

    fn visit_local(&mut self, local: &'ast Local) {
        visit::visit_local(self, local);
        let pattern = if let Pat::Type(typed) = &local.pat {
            &*typed.pat
        } else {
            &local.pat
        };
        if let (Pat::Ident(variable), Some(init)) = (pattern, &local.init) {
            self.bind(&variable.ident.to_string(), &init.expr);
        }
    }

    fn visit_expr_assign(&mut self, assignment: &'ast syn::ExprAssign) {
        visit::visit_expr_assign(self, assignment);
        if let Expr::Path(path) = &*assignment.left
            && let Some(variable) = path.path.get_ident()
        {
            self.bind(&variable.to_string(), &assignment.right);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(function) = &*call.func
            && let Some(member) = self.environment.member(&function.path)
        {
            match member {
                StdEnvMember::Read => {
                    self.mention_first_argument(call, EnvironmentVariableAccess::Read);
                }
                StdEnvMember::Set => {
                    self.mention_first_argument(call, EnvironmentVariableAccess::Set);
                }
                StdEnvMember::WholeEnvironment => {
                    let start = self.range(function.span()).start;
                    let end = self.range(call.paren_token.span.open()).end;
                    self.reading
                        .unlisted(UnlistedEnvironmentReadForm::WholeEnvironment, start..end);
                    for argument in &call.args {
                        self.visit_expr(argument);
                    }
                }
            }
            return;
        }
        let recorded = self.recorded();
        visit::visit_expr_call(self, call);
        if self.recorded() == recorded
            && let Expr::Path(function) = &*call.func
            && let Some(name) = function.path.segments.last()
        {
            self.write_through_unmodelled_call(&name.ident, None, &call.args);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        let recorded = self.recorded();
        visit::visit_expr_method_call(self, call);
        if self.recorded() == recorded {
            self.write_through_unmodelled_call(&call.method, Some(&call.receiver), &call.args);
        }
    }

    fn visit_expr_path(&mut self, path: &'ast ExprPath) {
        if self.environment.member(&path.path).is_some() {
            let range = self.range(path.span());
            self.reading
                .unlisted(UnlistedEnvironmentReadForm::ComputedName, range);
            return;
        }
        visit::visit_expr_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let Ok(arguments) = mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)
        else {
            return;
        };
        if let Some(name) = mac.path.get_ident() {
            self.read_formatting_macro(&name.to_string(), &arguments);
        }
        for argument in &arguments {
            self.visit_expr(argument);
        }
    }
}
