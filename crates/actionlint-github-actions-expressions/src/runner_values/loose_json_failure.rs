use crate::runner_values::runner_expression_value::RunnerExpressionValue;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberCollision {
    pub first_spelling: String,
    pub second_spelling: String,
    pub byte_offset_after_second_spelling: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LooseJsonReading {
    pub value: RunnerExpressionValue,
    pub member_collisions: Vec<MemberCollision>,
    pub integer_negative_zero_seen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LooseJsonSyntaxErrorReason {
    InvalidComment,
    UnterminatedComment,
    NestingTooDeep,
    ExpectedValue,
    InvalidLiteral,
    InvalidCharacterAfterLiteral { found: char },
    InvalidNumberCharacter { found: char },
    InvalidNonDecimalInteger,
    InvalidNumber,
    IntegerTooLong,
    InvalidStringEscape,
    UnterminatedString,
    IncompleteUnicodeEscape,
    InvalidUnicodeEscape,
    ExpectedMemberName,
    ExpectedColonAfterMemberName,
    ExpectedCommaOrObjectEnd,
    ExpectedConstructorOpeningParenthesis,
    ExpectedCommaOrArrayEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LooseJsonSyntaxError {
    pub byte_offset: usize,
    pub reason: LooseJsonSyntaxErrorReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LooseJsonReadFailure {
    Syntax(LooseJsonSyntaxError),
    UnsupportedConstructor {
        member_collisions: Vec<MemberCollision>,
        integer_negative_zero_seen: bool,
    },
}
