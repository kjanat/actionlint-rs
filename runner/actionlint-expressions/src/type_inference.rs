use std::collections::BTreeMap;

use actionlint_diagnostics::source_text::Span;

use crate::builtin_functions::BuiltinFunction;
use crate::builtin_functions::FunctionPlacement;
use crate::constant_evaluation::ConstantValue;
use crate::constant_evaluation::evaluate_constant;
use crate::context_names::ContextName;
use crate::expression_problems::ConfigurationVariableNameDefect;
use crate::expression_problems::ExpressionProblem;
use crate::expression_problems::ExpressionProblemKind;
use crate::expression_problems::JsonArgumentDefect;
use crate::expression_sites::SiteAvailability;
use crate::format_strings::FormatStringScan;
use crate::format_strings::scan_format_string;
use crate::runner_values::LooseJsonReadFailure;
use crate::runner_values::RunnerExpressionValue;
use crate::runner_values::read_loose_json;
use crate::runner_values::strict_json::is_strict_json;
use crate::syntax::Expression;
use crate::syntax::ExpressionKind;
use crate::syntax::Identifier;
use crate::value_types::ArrayOrigin;
use crate::value_types::ObjectType;
use crate::value_types::OtherProperties;
use crate::value_types::ValueType;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ContextTypes {
    types: BTreeMap<ContextName, ValueType>,
}

impl ContextTypes {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_context(mut self, context: ContextName, value_type: ValueType) -> Self {
        self.types.insert(context, value_type);
        self
    }

    pub fn type_of(&self, context: ContextName) -> ValueType {
        self.types.get(&context).cloned().unwrap_or(ValueType::Any)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ExpressionEnvironment<'types> {
    pub availability: SiteAvailability,
    pub context_types: &'types ContextTypes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionAnalysis {
    pub value_type: ValueType,
    pub problems: Vec<ExpressionProblem>,
    subexpression_types: BTreeMap<Span, ValueType>,
}

impl ExpressionAnalysis {
    pub fn type_of_subexpression(&self, subexpression: &Expression) -> Option<&ValueType> {
        self.subexpression_types.get(&subexpression.span)
    }
}

pub fn analyze_expression(
    expression: &Expression,
    environment: &ExpressionEnvironment<'_>,
) -> ExpressionAnalysis {
    let mut inference = Inference {
        environment,
        problems: Vec::new(),
        subexpression_types: BTreeMap::new(),
    };
    let value_type = inference.infer(expression);
    ExpressionAnalysis {
        value_type,
        problems: inference.problems,
        subexpression_types: inference.subexpression_types,
    }
}

struct Inference<'environment, 'types> {
    environment: &'environment ExpressionEnvironment<'types>,
    problems: Vec<ExpressionProblem>,
    subexpression_types: BTreeMap<Span, ValueType>,
}

impl Inference<'_, '_> {
    fn report(&mut self, kind: ExpressionProblemKind, span: Span) {
        self.problems.push(ExpressionProblem { kind, span });
    }

    fn infer(&mut self, expression: &Expression) -> ValueType {
        let value_type = self.infer_kind(expression);
        self.subexpression_types
            .insert(expression.span, value_type.clone());
        value_type
    }

    fn infer_kind(&mut self, expression: &Expression) -> ValueType {
        match &expression.kind {
            ExpressionKind::NullLiteral => ValueType::Null,
            ExpressionKind::BooleanLiteral(_) => ValueType::Boolean,
            ExpressionKind::IntegerLiteral(_) | ExpressionKind::FloatLiteral(_) => {
                ValueType::Number
            }
            ExpressionKind::StringLiteral(_) => ValueType::String,
            ExpressionKind::ContextAccess(identifier) => self.infer_context_access(identifier),
            ExpressionKind::PropertyDereference { receiver, property } => {
                let receiver_type = self.infer(receiver);
                self.check_configuration_variable_name(receiver, &property.spelling, property.span);
                self.infer_property(receiver_type, &property.spelling, property.span)
            }
            ExpressionKind::IndexAccess { operand, index } => {
                let operand_type = self.infer(operand);
                let index_type = self.infer(index);
                self.infer_index(operand, operand_type, index, index_type)
            }
            ExpressionKind::ObjectFilter { receiver } => {
                let receiver_type = self.infer(receiver);
                self.infer_object_filter(receiver_type, expression.span)
            }
            ExpressionKind::FunctionCall {
                function,
                arguments,
            } => self.infer_function_call(function, arguments),
            ExpressionKind::LogicalNot { operand } => {
                self.infer(operand);
                ValueType::Boolean
            }
            ExpressionKind::Comparison { left, right, .. } => {
                self.infer(left);
                self.infer(right);
                ValueType::Boolean
            }
            ExpressionKind::LogicalChain { operands, .. } => operands
                .iter()
                .map(|operand| self.infer(operand))
                .reduce(|merged, operand| merged.merged_with(&operand))
                .unwrap_or(ValueType::Any),
            ExpressionKind::Grouping { inner } => self.infer(inner),
            ExpressionKind::MissingAfterSyntaxError => ValueType::Any,
        }
    }

    fn infer_context_access(&mut self, identifier: &Identifier) -> ValueType {
        let Some(context) = ContextName::from_spelling(&identifier.spelling) else {
            let kind = match BuiltinFunction::from_spelling(&identifier.spelling) {
                Some(function) => ExpressionProblemKind::FunctionNameWithoutCall {
                    function,
                    spelling: identifier.spelling.clone(),
                },
                None => ExpressionProblemKind::UnknownContext {
                    spelling: identifier.spelling.clone(),
                },
            };
            self.report(kind, identifier.span);
            return ValueType::Any;
        };
        let availability = self.environment.availability;
        if !availability.allows_context(context) {
            self.report(
                ExpressionProblemKind::ContextNotAvailable {
                    context,
                    spelling: identifier.spelling.clone(),
                    available: availability.contexts,
                },
                identifier.span,
            );
            return ValueType::Any;
        }
        self.environment.context_types.type_of(context)
    }

    fn infer_property(&mut self, receiver: ValueType, property: &str, span: Span) -> ValueType {
        match receiver {
            ValueType::Any => ValueType::Any,
            ValueType::Object(object) => self.object_member(&object, property, span),
            ValueType::Array(array) if array.origin() == ArrayOrigin::ObjectFilter => {
                match array.element() {
                    ValueType::Any => ValueType::filtered_array_of(ValueType::Any),
                    ValueType::Object(element) => {
                        let member = self.object_member(element, property, span);
                        ValueType::filtered_array_of(member)
                    }
                    element @ ValueType::Null
                    | element @ ValueType::Boolean
                    | element @ ValueType::Number
                    | element @ ValueType::String
                    | element @ ValueType::Array(_) => {
                        self.report(
                            ExpressionProblemKind::PropertyFilterOnNonObjectElements {
                                property: property.to_owned(),
                                element: element.clone(),
                            },
                            span,
                        );
                        ValueType::Any
                    }
                }
            }
            found @ (ValueType::Null
            | ValueType::Boolean
            | ValueType::Number
            | ValueType::String
            | ValueType::Array(_)) => {
                self.report(
                    ExpressionProblemKind::PropertyAccessOnNonObject {
                        property: property.to_owned(),
                        found,
                    },
                    span,
                );
                ValueType::Any
            }
        }
    }

    fn object_member(&mut self, object: &ObjectType, property: &str, span: Span) -> ValueType {
        if let Some(member) = object.property(property) {
            return member.value_type.clone();
        }
        match object.other_properties() {
            OtherProperties::Typed(value_type) => (**value_type).clone(),
            OtherProperties::Rejected => {
                self.report(
                    ExpressionProblemKind::UnknownProperty {
                        property: property.to_owned(),
                        receiver: ValueType::Object(object.clone()),
                    },
                    span,
                );
                ValueType::Any
            }
            OtherProperties::Undocumented => {
                self.report(
                    ExpressionProblemKind::UndocumentedProperty {
                        property: property.to_owned(),
                        receiver: ValueType::Object(object.clone()),
                    },
                    span,
                );
                ValueType::Any
            }
        }
    }

    fn infer_index(
        &mut self,
        operand: &Expression,
        operand_type: ValueType,
        index: &Expression,
        index_type: ValueType,
    ) -> ValueType {
        if matches!(index_type, ValueType::Array(_) | ValueType::Object(_)) {
            match &operand_type {
                ValueType::Array(array) if array.origin() == ArrayOrigin::ObjectFilter => {
                    return ValueType::filtered_array_of(array.element().clone());
                }
                ValueType::Array(_) | ValueType::Object(_) => return ValueType::Null,
                ValueType::Any
                | ValueType::Null
                | ValueType::Boolean
                | ValueType::Number
                | ValueType::String => {}
            }
        }
        if let ExpressionKind::StringLiteral(key) = &index.kind {
            self.check_configuration_variable_name(operand, key, index.span);
        }
        match operand_type {
            ValueType::Any => ValueType::Any,
            ValueType::Array(array) if array.origin() == ArrayOrigin::ObjectFilter => {
                self.infer_index_of_filtered_elements(array.element(), index)
            }
            ValueType::Array(array) => array.element().clone(),
            ValueType::Object(object) => {
                let ExpressionKind::StringLiteral(key) = &index.kind else {
                    return match object.other_properties() {
                        OtherProperties::Typed(value_type) => (**value_type).clone(),
                        OtherProperties::Rejected | OtherProperties::Undocumented => ValueType::Any,
                    };
                };
                self.object_member(&object, key, index.span)
            }
            ValueType::Null | ValueType::Boolean | ValueType::Number | ValueType::String => {
                ValueType::Null
            }
        }
    }

    /// The runner applies an index to each element of a filtered array.
    ///
    /// - [`DTExpressions2` `Index.cs`, line 83][filtered-array-index]
    ///
    /// [filtered-array-index]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Operators/Index.cs#L83
    fn infer_index_of_filtered_elements(
        &mut self,
        element: &ValueType,
        index: &Expression,
    ) -> ValueType {
        match (element, &index.kind) {
            (ValueType::Array(array), _) => ValueType::filtered_array_of(array.element().clone()),
            (_, ExpressionKind::StringLiteral(key)) => self.infer_property(
                ValueType::filtered_array_of(element.clone()),
                key,
                index.span,
            ),
            (ValueType::Object(object), _) => {
                ValueType::filtered_array_of(match object.other_properties() {
                    OtherProperties::Typed(value_type) => (**value_type).clone(),
                    OtherProperties::Rejected | OtherProperties::Undocumented => ValueType::Any,
                })
            }
            (
                ValueType::Any
                | ValueType::Null
                | ValueType::Boolean
                | ValueType::Number
                | ValueType::String,
                _,
            ) => ValueType::filtered_array_of(ValueType::Any),
        }
    }

    fn infer_object_filter(&mut self, receiver: ValueType, span: Span) -> ValueType {
        match receiver {
            ValueType::Any => ValueType::filtered_array_of(ValueType::Any),
            ValueType::Array(array) => ValueType::filtered_array_of(array.element().clone()),
            ValueType::Object(object) => {
                let element = object
                    .properties()
                    .map(|property| property.value_type.clone())
                    .chain(match object.other_properties() {
                        OtherProperties::Typed(value_type) => Some((**value_type).clone()),
                        OtherProperties::Rejected | OtherProperties::Undocumented => None,
                    })
                    .reduce(|merged, element| merged.merged_with(&element))
                    .unwrap_or(ValueType::Any);
                ValueType::filtered_array_of(element)
            }
            found @ (ValueType::Null
            | ValueType::Boolean
            | ValueType::Number
            | ValueType::String) => {
                self.report(
                    ExpressionProblemKind::ObjectFilterOnPrimitive { found },
                    span,
                );
                ValueType::Any
            }
        }
    }

    fn check_configuration_variable_name(&mut self, receiver: &Expression, name: &str, span: Span) {
        let ExpressionKind::ContextAccess(context) = &receiver.kind else {
            return;
        };
        if ContextName::from_spelling(&context.spelling) != Some(ContextName::Vars) {
            return;
        }
        // The naming rules follow the GitHub documentation.
        //
        // - [Naming conventions for configuration variables][variable-naming]
        //
        // [variable-naming]: https://docs.github.com/en/actions/learn-github-actions/variables#naming-conventions-for-configuration-variables
        let defect = if name
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("github_"))
        {
            Some(ConfigurationVariableNameDefect::ReservedGithubPrefix)
        } else {
            name.chars()
                .find(|character| !character.is_ascii_alphanumeric() && *character != '_')
                .map(|character| {
                    ConfigurationVariableNameDefect::CharacterOutsideLettersDigitsAndUnderscore {
                        character,
                    }
                })
        };
        if let Some(defect) = defect {
            self.report(
                ExpressionProblemKind::InvalidConfigurationVariableName {
                    name: name.to_owned(),
                    defect,
                },
                span,
            );
        }
    }

    fn infer_function_call(
        &mut self,
        function: &Identifier,
        arguments: &[Expression],
    ) -> ValueType {
        let argument_types: Vec<ValueType> = arguments
            .iter()
            .map(|argument| self.infer(argument))
            .collect();
        let Some(builtin) = BuiltinFunction::from_spelling(&function.spelling) else {
            self.report(
                ExpressionProblemKind::UnknownFunction {
                    spelling: function.spelling.clone(),
                },
                function.span,
            );
            return ValueType::Any;
        };
        let accepted = match builtin.placement() {
            FunctionPlacement::Everywhere => builtin.default_argument_counts(),
            FunctionPlacement::WhereTheSiteAllowsIt => {
                match self.environment.availability.special_function(builtin) {
                    Some(available) => available.arguments,
                    None => {
                        self.report(
                            ExpressionProblemKind::SpecialFunctionNotAvailable {
                                function: builtin,
                                spelling: function.spelling.clone(),
                            },
                            function.span,
                        );
                        builtin.default_argument_counts()
                    }
                }
            }
        };
        if !accepted.accepts(arguments.len()) {
            self.report(
                ExpressionProblemKind::WrongArgumentCount {
                    function: builtin,
                    given: arguments.len(),
                    accepted,
                },
                function.span,
            );
            return return_type_of(builtin, &argument_types, arguments);
        }
        if builtin == BuiltinFunction::Case && arguments.len() % 2 == 0 {
            self.report(
                ExpressionProblemKind::EvenArgumentCountForCase {
                    given: arguments.len(),
                },
                function.span,
            );
            return ValueType::Any;
        }
        let mut argument_types_match = true;
        for (index, (argument, argument_type)) in arguments.iter().zip(&argument_types).enumerate()
        {
            let expected = builtin.parameter_type(index, arguments.len());
            if !expected.accepts(argument_type) {
                argument_types_match = false;
                self.report(
                    ExpressionProblemKind::ArgumentTypeMismatch {
                        function: builtin,
                        argument_position: index + 1,
                        expected,
                        found: argument_type.clone(),
                    },
                    argument.span,
                );
            }
        }
        if argument_types_match {
            self.check_constant_arguments(builtin, function, arguments);
        }
        return_type_of(builtin, &argument_types, arguments)
    }

    fn check_constant_arguments(
        &mut self,
        builtin: BuiltinFunction,
        function: &Identifier,
        arguments: &[Expression],
    ) {
        let Some(first) = arguments.first() else {
            return;
        };
        if builtin == BuiltinFunction::FromJson {
            self.check_json_argument(first);
            return;
        }
        let ExpressionKind::StringLiteral(text) = &first.kind else {
            return;
        };
        match builtin {
            BuiltinFunction::Format => {
                let supplied_argument_count = arguments.len() - 1;
                let kind = match scan_format_string(text, supplied_argument_count) {
                    FormatStringScan::Valid {
                        referenced_arguments,
                    } => {
                        for argument_index in (0..supplied_argument_count)
                            .filter(|index| !referenced_arguments.contains(index))
                        {
                            self.report(
                                ExpressionProblemKind::FormatArgumentNotReferenced {
                                    format: text.clone(),
                                    argument_index,
                                },
                                arguments
                                    .get(argument_index + 1)
                                    .map_or(function.span, |argument| argument.span),
                            );
                        }
                        return;
                    }
                    FormatStringScan::PlaceholderWithoutArgument { placeholder } => {
                        ExpressionProblemKind::FormatPlaceholderWithoutArgument {
                            format: text.clone(),
                            placeholder,
                            supplied_argument_count,
                        }
                    }
                    FormatStringScan::InvalidSyntax => ExpressionProblemKind::InvalidFormatString {
                        format: text.clone(),
                    },
                    FormatStringScan::UnsupportedFormatSpecifier { specifier } => {
                        ExpressionProblemKind::UnsupportedFormatSpecifier {
                            format: text.clone(),
                            specifier,
                        }
                    }
                };
                self.report(kind, function.span);
            }
            BuiltinFunction::FromJson
            | BuiltinFunction::Case
            | BuiltinFunction::Contains
            | BuiltinFunction::EndsWith
            | BuiltinFunction::Join
            | BuiltinFunction::StartsWith
            | BuiltinFunction::ToJson
            | BuiltinFunction::HashFiles
            | BuiltinFunction::Success
            | BuiltinFunction::Always
            | BuiltinFunction::Cancelled
            | BuiltinFunction::Failure => {}
        }
    }

    fn check_json_argument(&mut self, argument: &Expression) {
        let ConstantValue::Known(RunnerExpressionValue::String(text)) = evaluate_constant(argument)
        else {
            return;
        };
        match read_loose_json(&text) {
            Ok(reading) => {
                for collision in reading.member_collisions {
                    self.report(
                        ExpressionProblemKind::JsonMemberCollision {
                            first_spelling: collision.first_spelling,
                            second_spelling: collision.second_spelling,
                        },
                        argument.span,
                    );
                }
                if !is_strict_json(&text) {
                    self.report(ExpressionProblemKind::LenientJsonArgument, argument.span);
                }
            }
            Err(failure) => {
                let defect = match failure {
                    LooseJsonReadFailure::Syntax(error) => JsonArgumentDefect::Syntax {
                        reason: error.reason,
                        byte_offset: error.byte_offset,
                    },
                    LooseJsonReadFailure::UnsupportedConstructor { .. } => {
                        JsonArgumentDefect::UnsupportedConstructor
                    }
                };
                self.report(
                    ExpressionProblemKind::InvalidJsonArgument { defect },
                    argument.span,
                );
            }
        }
    }
}

fn return_type_of(
    builtin: BuiltinFunction,
    argument_types: &[ValueType],
    arguments: &[Expression],
) -> ValueType {
    match builtin {
        BuiltinFunction::Contains
        | BuiltinFunction::StartsWith
        | BuiltinFunction::EndsWith
        | BuiltinFunction::Success
        | BuiltinFunction::Always
        | BuiltinFunction::Cancelled
        | BuiltinFunction::Failure => ValueType::Boolean,
        BuiltinFunction::Format
        | BuiltinFunction::Join
        | BuiltinFunction::ToJson
        | BuiltinFunction::HashFiles => ValueType::String,
        BuiltinFunction::FromJson => match arguments.first().map(|argument| &argument.kind) {
            Some(ExpressionKind::StringLiteral(text)) => read_loose_json(text)
                .map_or(ValueType::Any, |reading| {
                    ValueType::of_json_value(&reading.value)
                }),
            _ => ValueType::Any,
        },
        BuiltinFunction::Case => argument_types
            .iter()
            .enumerate()
            .filter(|(index, _)| index % 2 == 1 || index + 1 == argument_types.len())
            .map(|(_, value_type)| value_type.clone())
            .reduce(|merged, value_type| merged.merged_with(&value_type))
            .unwrap_or(ValueType::Any),
    }
}
