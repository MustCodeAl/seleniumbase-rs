//@ rules: api-deref-polymorphism
//@ file: src/api/session.rs

pub struct Wrapper(String);

impl Wrapper {
    pub fn inner(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Wrapper {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Deref;

    struct TestGuard(u8);

    impl Deref for TestGuard {
        type Target = u8;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
}
