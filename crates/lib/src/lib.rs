pub fn name() -> &'static str {
    "hanlin"
}

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn reports() {
        assert_eq!(name(), "hanlin");
    }
}
