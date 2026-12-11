//! Rough token count used when a program does not report its own: about 4 characters per token.

pub fn estimate_tokens(text: &str) -> u64 {
    let n = text.chars().count() as u64;
    n.div_ceil(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_characters_make_a_token_and_empty_is_zero() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens("çğş"), 1);
    }
}
