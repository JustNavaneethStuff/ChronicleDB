//! Identifier comparison helpers.
//!
//! Unquoted SQL identifiers are matched case-insensitively while preserving the
//! spelling from `CREATE TABLE` for display.

/// Returns true when two identifier spellings refer to the same name.
#[must_use]
pub fn names_eq(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

/// Normalized lookup key for catalog maps.
#[must_use]
pub fn lookup_key(name: &str) -> String {
    name.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_names() {
        assert!(names_eq("Users", "users"));
        assert!(!names_eq("user", "users"));
        assert_eq!(lookup_key("Users"), "users");
    }
}
