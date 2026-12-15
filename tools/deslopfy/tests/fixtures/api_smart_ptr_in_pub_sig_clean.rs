//@ rules: api-smart-ptr-in-pub-sig
//@ file: src/browser/handle.rs

use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct ClientHandle {
    inner: Arc<String>,
}

impl ClientHandle {
    pub fn new(label: &str) -> Self {
        Self {
            inner: Arc::new(label.to_owned()),
        }
    }

    pub fn label(&self) -> &str {
        &self.inner
    }
}

pub(crate) fn crate_shared() -> Arc<String> {
    Arc::new(String::new())
}

fn local_rc() -> Rc<u8> {
    Rc::new(1)
}
