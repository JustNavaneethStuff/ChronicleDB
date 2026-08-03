//! Property tests: lexer/parser return `Ok`/`Err` and never panic.

use chronicle_sql::{parse, tokenize};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn tokenize_never_panics(input in "\\PC{0,96}") {
        let _ = tokenize(&input);
    }

    #[test]
    fn parse_never_panics(input in "\\PC{0,96}") {
        let _ = parse(&input);
    }

    #[test]
    fn parse_valid_select_shapes(
        suffix in "[a-z]{1,6}",
        n in 0i64..100
    ) {
        // Prefix avoids accidental SQL keywords such as `on` / `or`.
        let col = format!("c{suffix}");
        let table = format!("t{suffix}");
        let sql = format!("SELECT {col} FROM {table} WHERE {col} = {n};");
        let script = parse(&sql).expect("parse select");
        prop_assert_eq!(script.statements.len(), 1);
    }
}
