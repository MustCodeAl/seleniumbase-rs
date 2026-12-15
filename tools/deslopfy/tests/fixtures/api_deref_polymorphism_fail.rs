//@ rules: api-deref-polymorphism
//@ file: src/api/session.rs

use std::ops::{Deref, DerefMut};

pub struct Wrapper(String);

impl Deref for Wrapper { //~ api-deref-polymorphism: Deref
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Wrapper { //~ api-deref-polymorphism: DerefMut
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl std::ops::Deref for crate::Other { //~ api-deref-polymorphism: Deref
    type Target = u8;

    fn deref(&self) -> &Self::Target {
        &0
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
