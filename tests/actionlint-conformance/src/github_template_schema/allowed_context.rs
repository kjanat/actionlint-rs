use super::names::ContextName;
use super::names::FunctionName;

const UNBOUNDED_MARKER: &str = "MAX";
const FORBIDDEN_NAME_CHARACTERS: [char; 3] = ['(', ')', ','];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MaximumArgumentCount {
    Bounded(u32),
    Unbounded,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AllowedContext {
    NamedContext {
        name: ContextName,
    },
    Function {
        name: FunctionName,
        minimum_argument_count: u32,
        maximum_argument_count: MaximumArgumentCount,
    },
}

fn is_valid_name(text: &str) -> bool {
    !text.is_empty()
        && !text.contains(FORBIDDEN_NAME_CHARACTERS)
        && !text.contains(char::is_whitespace)
}

fn parse_function(text: &str) -> Option<AllowedContext> {
    let (name, remainder) = text.split_once('(')?;
    let arguments = remainder.strip_suffix(')')?;
    let (minimum_text, maximum_text) = arguments.split_once(',')?;
    if !is_valid_name(name) {
        return None;
    }
    let minimum_argument_count = minimum_text.parse::<u32>().ok()?;
    let maximum_argument_count = if maximum_text == UNBOUNDED_MARKER {
        MaximumArgumentCount::Unbounded
    } else {
        let bound = maximum_text.parse::<u32>().ok()?;
        if bound < minimum_argument_count {
            return None;
        }
        MaximumArgumentCount::Bounded(bound)
    };
    Some(AllowedContext::Function {
        name: FunctionName::new(name),
        minimum_argument_count,
        maximum_argument_count,
    })
}

impl AllowedContext {
    pub fn parse(text: &str) -> Option<Self> {
        if text.contains(FORBIDDEN_NAME_CHARACTERS) {
            return parse_function(text);
        }
        if is_valid_name(text) {
            return Some(Self::NamedContext {
                name: ContextName::new(text),
            });
        }
        None
    }
}
