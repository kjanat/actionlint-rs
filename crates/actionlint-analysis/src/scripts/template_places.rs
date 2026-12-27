use std::ops::Range;

use actionlint_diagnostics::source_text::RangeLookup;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::step_shells::ShellDialect;
use shuck_ast::SimpleCommand;
use shuck_ast::Word;
use shuck_ast::WordPart;
use shuck_ast::WordPartNode;
use shuck_ast::static_word_text;
use shuck_indexer::Indexer;
use shuck_indexer::RegionKind;

use crate::scripts::run_script_variables::TEMPLATE_BYTE_STAND_IN;
use crate::scripts::run_script_variables::byte_range;
use crate::scripts::run_script_variables::parse_shell_script;
use crate::scripts::run_script_variables::template_ranges;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandPrintingItsArguments {
    Echo,
    Printf,
}

impl CommandPrintingItsArguments {
    fn named(name: &str) -> Option<Self> {
        match name {
            "echo" => Some(Self::Echo),
            "printf" => Some(Self::Printf),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Echo => "echo",
            Self::Printf => "printf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplatePlaceInShellScript {
    DataArgumentOf(CommandPrintingItsArguments),
    OutsideEveryKnownDataArgument,
}

/// The quotes or the construct directly around a template, which decide the characters that end it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotingAroundTemplate {
    Unquoted,
    SingleQuotes,
    DoubleQuotes,
    /// The body of a here document, an arithmetic expression, or a script that fails to parse.
    Other,
}

impl QuotingAroundTemplate {
    fn of(region: Option<RegionKind>) -> Self {
        match region {
            None | Some(RegionKind::CommandSubstitution | RegionKind::Conditional) => {
                Self::Unquoted
            }
            Some(RegionKind::SingleQuoted) => Self::SingleQuotes,
            Some(RegionKind::DoubleQuoted) => Self::DoubleQuotes,
            Some(RegionKind::Heredoc | RegionKind::Arithmetic) => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateInShellScript {
    pub template_byte_range: Range<usize>,
    pub place: TemplatePlaceInShellScript,
    pub quoting: QuotingAroundTemplate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DataArgumentWord {
    pub(crate) byte_range: Range<usize>,
    pub(crate) command: CommandPrintingItsArguments,
}

pub fn read_template_places_in_shell_script(
    script: &str,
    dialect: ShellDialect,
) -> Vec<TemplateInShellScript> {
    let (templates, data_arguments): (Vec<(Range<usize>, QuotingAroundTemplate)>, Vec<_>) =
        match parse_shell_script(script, dialect) {
            Ok(parsed) => {
                let indexer = Indexer::new(&parsed.source, &parsed.parsed);
                let templates = parsed
                    .template_ranges
                    .into_iter()
                    .map(|range| {
                        let region = u32::try_from(range.start)
                            .ok()
                            .and_then(|start| indexer.region_index().region_at(start.into()));
                        (range, QuotingAroundTemplate::of(region))
                    })
                    .collect();
                let data_arguments = parsed
                    .data_arguments
                    .into_iter()
                    .filter(|argument| !parsed.function_names.contains(argument.command.name()))
                    .collect();
                (templates, data_arguments)
            }
            Err(_) => (
                template_ranges(script)
                    .into_iter()
                    .map(|range| (range, QuotingAroundTemplate::Other))
                    .collect(),
                Vec::new(),
            ),
        };
    let span_of = |range: &Range<usize>| Span::between_offsets_saturating(range.start, range.end);
    let places_of_arguments = RangeLookup::of_spans(
        data_arguments
            .iter()
            .map(|argument| span_of(&argument.byte_range)),
    );
    templates
        .into_iter()
        .map(|(template_byte_range, quoting)| {
            let place = places_of_arguments
                .first_containing(span_of(&template_byte_range))
                .and_then(|number| data_arguments.get(number))
                .map_or(
                    TemplatePlaceInShellScript::OutsideEveryKnownDataArgument,
                    |argument| TemplatePlaceInShellScript::DataArgumentOf(argument.command),
                );
            TemplateInShellScript {
                template_byte_range,
                place,
                quoting,
            }
        })
        .collect()
}

pub(crate) fn data_argument_words(command: &SimpleCommand, source: &str) -> Vec<DataArgumentWord> {
    let Some(command_printing_its_arguments) = static_word_text(&command.name, source)
        .and_then(|name| CommandPrintingItsArguments::named(&name))
    else {
        return Vec::new();
    };
    command
        .args
        .iter()
        .filter(|argument| {
            holds_only_plain_text_and_quotes(&argument.parts)
                && !may_form_a_redirection(argument, source)
        })
        .map(|argument| DataArgumentWord {
            byte_range: byte_range(argument.span),
            command: command_printing_its_arguments,
        })
        .collect()
}

fn holds_only_plain_text_and_quotes(parts: &[WordPartNode]) -> bool {
    parts.iter().all(|part| {
        if let WordPart::DoubleQuoted {
            parts,
            dollar: false,
        } = &part.kind
        {
            return holds_only_plain_text_and_quotes(parts);
        }
        matches!(
            part.kind,
            WordPart::Literal(_) | WordPart::SingleQuoted { dollar: false, .. }
        )
    })
}

/// An unquoted word of digits right before `<` or `>` is the file descriptor of the redirection,
/// and bash reads `{name}` there as a variable that receives the descriptor.
///
/// - [Bash Reference Manual, Redirections][redirections]
///
/// [redirections]: https://www.gnu.org/software/bash/manual/html_node/Redirections.html
fn may_form_a_redirection(argument: &Word, source: &str) -> bool {
    let range = byte_range(argument.span);
    let before_a_redirection_operator = source
        .as_bytes()
        .get(range.end)
        .is_some_and(|next| matches!(next, b'<' | b'>'));
    let [
        WordPartNode {
            kind: WordPart::Literal(_),
            ..
        },
    ] = argument.parts.as_slice()
    else {
        return false;
    };
    let text = &source[range];
    let descriptor_number = text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == TEMPLATE_BYTE_STAND_IN);
    let descriptor_variable = text.starts_with('{') && text.ends_with('}');
    before_a_redirection_operator && (descriptor_number || descriptor_variable)
}
