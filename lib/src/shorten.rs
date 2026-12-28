// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Shortening ids for log lines.

/// The first `max` characters of `text`, or all of it if it is shorter.
///
/// Ids are ASCII, but what a peer sends need not be: cutting a string at a byte position panics in
/// the middle of a character, and a release build ends the whole node on a panic.
pub fn shorten(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::shorten;

    #[test]
    fn cuts_between_characters_only() {
        assert_eq!(shorten("0123456789", 8), "01234567");
        assert_eq!(shorten("0123", 8), "0123");
        assert_eq!(shorten("", 8), "");
        assert_eq!(shorten("0123456é89", 8), "0123456é");
        assert_eq!(shorten("ééééé", 3), "ééé");
    }
}
