//! Fixture: comments, literals and cfg(test) bodies must not count.
// A comment with braces { fn hidden() {} and strings "x" is ignored.

pub(crate) fn greeting<'a>(name: &'a str) -> &'a str {
    // A line comment containing } and fn ignored() {
    let _raw = r#"fn fake() -> u8 { 1 } // not code"#;
    let _multi = "line one {
line two }";
    if name.is_empty() { "world" } else { name }
}

#[cfg(test)]
mod tests {
    fn ignored_test_helper() {
        let _ = "fn also_not_real() {}";
    }
}
