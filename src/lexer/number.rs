#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntError {
    NoDigits,
    Overflow,
}

pub fn parse_int(text: &str) -> Result<u16, IntError> {
    let (radix, digits) = if let Some(rest) = text.strip_prefix("0b") {
        (2, rest)
    } else if let Some(rest) = text.strip_prefix("0x") {
        (16, rest)
    } else {
        (10, text)
    };
    let cleaned: String = digits.chars().filter(|&c| c != '_').collect();
    if cleaned.is_empty() {
        return Err(IntError::NoDigits);
    }
    u16::from_str_radix(&cleaned, radix).map_err(|_| IntError::Overflow)
}
