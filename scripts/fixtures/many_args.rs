// Fixture: parameter counting includes receivers; cfg(test) helpers are ignored.
pub(crate) struct Fixture;

impl Fixture {
    pub(crate) fn many(&self, a: u8, b: u8, c: u8, d: u8, e: u8) -> u8 {
        a + b + c + d + e
    }
}

#[cfg(test)]
mod tests {
    fn ignored_test_helper(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8) -> u8 {
        a + b + c + d + e + f
    }
}
