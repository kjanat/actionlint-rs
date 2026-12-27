const MANTISSA_BIT_COUNT: usize = 53;
const FRACTION_BIT_COUNT: u32 = 52;
const EXPONENT_BIAS: u64 = 1023;
const LARGEST_FINITE_BIT_LENGTH: usize = 1024;
const SIGN_BIT_SHIFT: u32 = 63;
const LIMB_BIT_COUNT: usize = 32;

fn multiply_by_ten_and_add(limbs: &mut Vec<u32>, addend: u32) {
    let mut carry = u64::from(addend);
    for limb in limbs.iter_mut() {
        let product_bytes = (u64::from(*limb) * 10 + carry).to_le_bytes();
        *limb = u32::from_le_bytes([
            product_bytes[0],
            product_bytes[1],
            product_bytes[2],
            product_bytes[3],
        ]);
        carry = u64::from(u32::from_le_bytes([
            product_bytes[4],
            product_bytes[5],
            product_bytes[6],
            product_bytes[7],
        ]));
    }
    if carry > 0 {
        limbs.push(u32::try_from(carry).unwrap_or_default());
    }
}

fn bit_at(limbs: &[u32], position: usize) -> u64 {
    limbs.get(position / LIMB_BIT_COUNT).map_or(0, |limb| {
        u64::from((limb >> (position % LIMB_BIT_COUNT)) & 1)
    })
}

fn bit_length(limbs: &[u32]) -> usize {
    (0..limbs.len() * LIMB_BIT_COUNT)
        .rev()
        .find(|position| bit_at(limbs, *position) == 1)
        .map_or(0, |position| position + 1)
}

pub(crate) fn truncate_integer_beyond_signed_64_bit_range(
    negative: bool,
    decimal_digits: &str,
) -> f64 {
    let mut limbs = vec![0_u32];
    for digit in decimal_digits
        .chars()
        .filter_map(|digit| digit.to_digit(10))
    {
        multiply_by_ten_and_add(&mut limbs, digit);
    }
    let length = bit_length(&limbs);
    if length > LARGEST_FINITE_BIT_LENGTH {
        return if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let mantissa = (length.saturating_sub(MANTISSA_BIT_COUNT)..length)
        .rev()
        .fold(0_u64, |mantissa, position| {
            (mantissa << 1) | bit_at(&limbs, position)
        });
    let exponent = u64::try_from(length - 1).unwrap_or_default() + EXPONENT_BIAS;
    let fraction = mantissa & ((1_u64 << FRACTION_BIT_COUNT) - 1);
    let sign = u64::from(negative) << SIGN_BIT_SHIFT;
    f64::from_bits(sign | (exponent << FRACTION_BIT_COUNT) | fraction)
}

#[cfg(test)]
pub(crate) const MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS: &str = "179769313486231570814527423731704356798070567525844996598917476803157260780028538760589558632766878171540458953514382464234321326889464182768467546703537516986049910576551282076245490090389328944075868508455133942304583236903222948165808559332123348274797826204144723168738177180919299881250404026184124858368";

#[cfg(test)]
pub(crate) const ONE_ABOVE_MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS: &str = "179769313486231570814527423731704356798070567525844996598917476803157260780028538760589558632766878171540458953514382464234321326889464182768467546703537516986049910576551282076245490090389328944075868508455133942304583236903222948165808559332123348274797826204144723168738177180919299881250404026184124858369";

#[cfg(test)]
pub(crate) const TWO_TO_THE_POWER_OF_1024_DECIMAL_DIGITS: &str = "179769313486231590772930519078902473361797697894230657273430081157732675805500963132708477322407536021120113879871393357658789768814416622492847430639474124377767893424865485276302219601246094119453082952085005768838150682342462881473913110540827237163350510684586298239947245938479716304835356329624224137216";

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE_OF_TABLE: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/runnerjson/integer_reference_test.go#L22";

    fn power_of_two(exponent: i32) -> f64 {
        2.0_f64.powi(exponent)
    }

    #[test]
    fn truncates_to_fifty_three_significant_bits_toward_zero() {
        for (negative, digits, expected) in [
            (false, "9223372036854775808", power_of_two(63)),
            (false, "18446744073709551615", power_of_two(64) - 2048.0),
            (true, "18446744073709551615", -(power_of_two(64) - 2048.0)),
            (false, "9223372036854777855", power_of_two(63)),
            (true, "9223372036854777855", -power_of_two(63)),
            (true, "9223372036854775809", -power_of_two(63)),
        ] {
            similar_asserts::assert_eq!(
                actual: truncate_integer_beyond_signed_64_bit_range(negative, digits),
                expected: expected,
                "{SOURCE_OF_TABLE} {digits}"
            );
        }
    }

    #[test]
    fn maximum_finite_double_is_preserved_and_the_next_integer_truncates_back_to_it() {
        for digits in [
            MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS,
            ONE_ABOVE_MAXIMUM_FINITE_DOUBLE_DECIMAL_DIGITS,
        ] {
            similar_asserts::assert_eq!(
                actual: truncate_integer_beyond_signed_64_bit_range(false, digits),
                expected: f64::MAX
            );
            similar_asserts::assert_eq!(
                actual: truncate_integer_beyond_signed_64_bit_range(true, digits),
                expected: f64::MIN
            );
        }
    }

    #[test]
    fn two_to_the_power_of_1024_overflows_to_infinity() {
        similar_asserts::assert_eq!(
            actual: truncate_integer_beyond_signed_64_bit_range(
                false,
                TWO_TO_THE_POWER_OF_1024_DECIMAL_DIGITS
            ),
            expected: f64::INFINITY
        );
        similar_asserts::assert_eq!(
            actual: truncate_integer_beyond_signed_64_bit_range(
                true,
                TWO_TO_THE_POWER_OF_1024_DECIMAL_DIGITS
            ),
            expected: f64::NEG_INFINITY
        );
    }
}
