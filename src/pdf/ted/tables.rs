//! The bar patterns and Reed-Solomon factors of PDF417, copied from the PHP package.

use std::sync::LazyLock;

/// Bar patterns, one table of 929 per row cluster.
pub(super) static PATTERNS: LazyLock<Vec<Vec<u32>>> =
    LazyLock::new(|| parse(include_str!("../../../resources/pdf417/codewords.bin")));

/// Reed-Solomon factors, one list per security level.
pub(super) static FACTORS: LazyLock<Vec<Vec<u32>>> = LazyLock::new(|| {
    parse(include_str!(
        "../../../resources/pdf417/error_correction.bin"
    ))
});

/// Reads a PHP-serialized list of integer lists, such as `a:1:{i:0;a:2:{i:0;i:27;i:1;i:917;}}`.
fn parse(serialized: &str) -> Vec<Vec<u32>> {
    // Every list starts at a `{` (the first one is the outer list) and holds `i:key;i:value;`
    // pairs, so every second integer is a value.
    serialized
        .split('{')
        .skip(2)
        .map(|list| {
            list.split(['}', 'a'])
                .next()
                .unwrap_or_default()
                .split(';')
                .filter_map(|entry| entry.strip_prefix("i:")?.parse().ok())
                .skip(1)
                .step_by(2)
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_complete() {
        assert_eq!(PATTERNS.len(), 3);
        assert!(PATTERNS.iter().all(|table| table.len() == 929));

        let sizes: Vec<usize> = FACTORS.iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 4, 8, 16, 32, 64, 128, 256, 512]);
    }
}
