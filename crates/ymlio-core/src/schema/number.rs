//! Exact decimal numbers. With rounded ones, 0.0075 is no multiple of 0.0001.

use std::cmp::Ordering;

/// The digits times a power of ten, without zeros at both ends. Zero has no digits.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Decimal {
    is_negative: bool,
    digits: Vec<u8>,
    exponent: i64,
}

impl Decimal {
    /// `None` for anything but digits with a sign, a dot and an exponent.
    pub(super) fn read(text: &str) -> Option<Decimal> {
        let (is_negative, text) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (number, exponent) = match text.split_once(['e', 'E']) {
            Some((number, exponent)) => (number, exponent.parse::<i32>().ok()?.into()),
            None => (text, 0),
        };
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        let digits: Vec<u8> = whole.bytes().chain(fraction.bytes()).collect();
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let exponent = exponent - i64::try_from(fraction.len()).ok()?;
        Some(Decimal::new(is_negative, &digits, exponent))
    }

    fn new(is_negative: bool, digits: &[u8], exponent: i64) -> Decimal {
        let is_zero = |digit: &&u8| **digit == b'0';
        let behind = digits.iter().rev().take_while(is_zero).count();
        let digits: Vec<u8> = digits
            .iter()
            .take(digits.len() - behind)
            .skip_while(|digit| is_zero(digit))
            .copied()
            .collect();
        if digits.is_empty() {
            return Decimal {
                is_negative: false,
                digits,
                exponent: 0,
            };
        }
        let exponent = exponent + i64::try_from(behind).unwrap_or_default();
        Decimal {
            is_negative,
            digits,
            exponent,
        }
    }

    pub(super) fn is_whole(&self) -> bool {
        self.exponent >= 0
    }

    /// `None` if it is negative, too large or no whole number.
    pub(super) fn count(&self) -> Option<usize> {
        self.is_whole().then(|| self.to_string().parse().ok())?
    }

    /// Always true for a step of zero and for numbers with thousands of digits.
    pub(super) fn is_multiple_of(&self, step: &Decimal) -> bool {
        const MOST_ZEROS: i64 = 5000;
        let shift = self.exponent - step.exponent;
        if self.digits.is_empty() || step.digits.is_empty() || shift.abs() > MOST_ZEROS {
            return true;
        }
        let zeros = |count: i64| std::iter::repeat_n(b'0', usize::try_from(count).unwrap_or_default());
        let step: Vec<u8> = step.digits.iter().copied().chain(zeros(-shift)).collect();
        let mut rest = Vec::new();
        for digit in self.digits.iter().copied().chain(zeros(shift)) {
            if !rest.is_empty() || digit != b'0' {
                rest.push(digit);
            }
            while is_at_least(&rest, &step) {
                rest = difference(&rest, &step);
            }
        }
        rest.is_empty()
    }

    fn size(&self) -> i64 {
        self.exponent + i64::try_from(self.digits.len()).unwrap_or(i64::MAX / 2)
    }

    /// Without the sign.
    fn cmp_size(&self, other: &Decimal) -> Ordering {
        match (self.digits.is_empty(), other.digits.is_empty()) {
            (false, false) => self
                .size()
                .cmp(&other.size())
                .then_with(|| self.digits.cmp(&other.digits)),
            (one, two) => two.cmp(&one),
        }
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Decimal) -> Ordering {
        match (self.is_negative, other.is_negative) {
            (false, false) => self.cmp_size(other),
            (true, true) => other.cmp_size(self),
            (one, two) => two.cmp(&one),
        }
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Decimal) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Such as `-0.5`, and with an exponent if there would be many zeros.
impl std::fmt::Display for Decimal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const MOST_ZEROS: i64 = 20;
        let sign = if self.is_negative { "-" } else { "" };
        let digits = String::from_utf8_lossy(&self.digits);
        let zeros = |count: i64| "0".repeat(usize::try_from(count).unwrap_or_default());
        match self.size() {
            _ if self.digits.is_empty() => formatter.write_str("0"),
            _ if self.exponent > MOST_ZEROS => write!(formatter, "{sign}{digits}e{}", self.exponent),
            _ if self.exponent >= 0 => write!(formatter, "{sign}{digits}{}", zeros(self.exponent)),
            size if size > 0 => {
                let (whole, fraction) = digits
                    .split_at_checked(usize::try_from(size).unwrap_or_default())
                    .unwrap_or_default();
                write!(formatter, "{sign}{whole}.{fraction}")
            }
            size if size > -MOST_ZEROS => write!(formatter, "{sign}0.{}{digits}", zeros(-size)),
            _ => write!(formatter, "{sign}{digits}e{}", self.exponent),
        }
    }
}

fn is_at_least(number: &[u8], other: &[u8]) -> bool {
    number.len().cmp(&other.len()).then_with(|| number.cmp(other)).is_ge()
}

/// Of two numbers without zeros in front, the larger one first.
fn difference(larger: &[u8], smaller: &[u8]) -> Vec<u8> {
    let mut borrowed = 0;
    let smaller = smaller.iter().rev().copied().chain(std::iter::repeat(b'0'));
    let digits = larger.iter().rev().zip(smaller).map(|(one, two)| {
        let two = two - b'0' + borrowed;
        let one = one - b'0';
        borrowed = u8::from(one < two);
        one + 10 * borrowed - two + b'0'
    });
    let mut digits: Vec<u8> = digits.collect();
    while digits.last() == Some(&b'0') {
        digits.pop();
    }
    digits.reverse();
    digits
}

#[cfg(test)]
mod tests {
    use super::Decimal;

    fn number(text: &str) -> Decimal {
        Decimal::read(text).unwrap()
    }

    #[test]
    fn numbers_are_read_and_written() {
        for (text, expected) in [
            ("1", "1"),
            ("-0", "0"),
            ("0.0", "0"),
            ("+1.50", "1.5"),
            ("100", "100"),
            ("1e3", "1000"),
            ("1.5E-3", "0.0015"),
            ("-12.340e1", "-123.4"),
            (".5", "0.5"),
            ("7.", "7"),
            ("1e30", "1e30"),
            ("1e-30", "1e-30"),
        ] {
            assert_eq!(number(text).to_string(), expected, "{text}");
        }
        for text in [
            "",
            ".",
            "x",
            "1x",
            "0x1F",
            "1e",
            "1e99999999999",
            "1.2.3",
            "--1",
            ".inf",
        ] {
            assert_eq!(Decimal::read(text), None, "{text}");
        }
    }

    #[test]
    fn numbers_have_an_order() {
        let sorted = [
            "-1e9", "-10", "-9.5", "-0.1", "0", "0.09", "0.1", "0.11", "2", "10", "10.5", "1e9",
        ]
        .map(number);
        assert!(sorted.is_sorted_by(|one, two| one < two));
        assert_eq!(number("1.0"), number("1"));
    }

    #[test]
    fn multiples_are_exact() {
        for (one, step, is_multiple) in [
            ("0.0075", "0.0001", true),
            ("0.00751", "0.0001", false),
            ("10", "2", true),
            ("7", "2", false),
            ("4.5", "1.5", true),
            ("35", "1.5", false),
            ("0", "3", true),
            ("-6", "4", false),
            ("-8", "4", true),
            ("1e30", "7", false),
            ("12391239123", "1e-8", true),
            ("1e308", "0.123456789", false),
            ("100", "1000", false),
            ("3000", "1000", true),
        ] {
            assert_eq!(
                number(one).is_multiple_of(&number(step)),
                is_multiple,
                "{one} and {step}"
            );
        }
    }

    #[test]
    fn a_count_is_a_whole_number() {
        assert_eq!(number("2.0").count(), Some(2));
        assert_eq!(number("0").count(), Some(0));
        for text in ["-1", "1.5", "1e30"] {
            assert_eq!(number(text).count(), None, "{text}");
        }
    }
}
