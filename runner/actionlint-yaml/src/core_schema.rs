#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreSchemaScalarKind {
    Null,
    Boolean,
    Integer,
    FloatingPoint,
    String,
}

/// The patterns follow the core schema matchers of the runner.
///
/// - [`YamlObjectReader.cs`, lines 474 to 717][core-schema-matchers]
///
/// [core-schema-matchers]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs#L474-L717
pub fn classify_plain_scalar(text: &str) -> CoreSchemaScalarKind {
    if matches!(text, "" | "~" | "null" | "Null" | "NULL") {
        CoreSchemaScalarKind::Null
    } else if matches!(text, "true" | "True" | "TRUE" | "false" | "False" | "FALSE") {
        CoreSchemaScalarKind::Boolean
    } else if is_core_schema_integer(text) {
        CoreSchemaScalarKind::Integer
    } else if is_core_schema_floating_point(text) {
        CoreSchemaScalarKind::FloatingPoint
    } else {
        CoreSchemaScalarKind::String
    }
}

fn is_digits(text: &str, radix: u32) -> bool {
    !text.is_empty() && text.chars().all(|character| character.is_digit(radix))
}

fn is_core_schema_integer(text: &str) -> bool {
    if let Some(hexadecimal) = text.strip_prefix("0x") {
        return is_digits(hexadecimal, 16);
    }
    if let Some(octal) = text.strip_prefix("0o") {
        return is_digits(octal, 8);
    }
    is_digits(text.strip_prefix(['-', '+']).unwrap_or(text), 10)
}

fn is_core_schema_floating_point(text: &str) -> bool {
    if matches!(
        text,
        ".inf"
            | ".Inf"
            | ".INF"
            | "+.inf"
            | "+.Inf"
            | "+.INF"
            | "-.inf"
            | "-.Inf"
            | "-.INF"
            | ".nan"
            | ".NaN"
            | ".NAN"
    ) {
        return true;
    }
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let mantissa_is_valid = match mantissa.split_once('.') {
        Some((whole, fraction)) => {
            (whole.is_empty() && is_digits(fraction, 10))
                || (is_digits(whole, 10) && (fraction.is_empty() || is_digits(fraction, 10)))
        }
        None => is_digits(mantissa, 10),
    };
    let exponent_is_valid = exponent.is_none_or(|exponent| {
        is_digits(exponent.strip_prefix(['-', '+']).unwrap_or(exponent), 10)
    });
    mantissa_is_valid && exponent_is_valid
}
