//@ rules: api-pre-main-ctor
//@ file: src/foundation/state.rs

#[ctor] //~ api-pre-main-ctor: ctor
fn init_global() {}

#[ctor::ctor] //~ api-pre-main-ctor: ctor::ctor
fn init_qualified() {}

#[dtor] //~ api-pre-main-ctor: dtor
fn cleanup_global() {}

#[ctor::dtor] //~ api-pre-main-ctor: ctor::dtor
fn cleanup_qualified() {}

#[cfg(test)]
mod tests {
    #[ctor]
    fn test_init() {}
}
