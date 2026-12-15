//@ rules: api-smart-ptr-in-pub-sig
//@ file: src/browser/handle.rs

use std::rc::Rc;
use std::sync::Arc;

pub fn accept_arc(cfg: Arc<String>) -> usize { //~ api-smart-ptr-in-pub-sig: Arc
    cfg.len()
}

pub fn return_rc() -> Rc<String> { //~ api-smart-ptr-in-pub-sig: Rc
    Rc::new(String::new())
}

pub fn nested_return() -> Option<std::sync::Arc<u32>> { //~ api-smart-ptr-in-pub-sig: Arc
    None
}

pub trait Handle {
    fn shared(&self) -> Arc<u32>; //~ api-smart-ptr-in-pub-sig: Arc
}

pub(crate) fn internal_arc(cfg: Arc<String>) -> Arc<String> {
    cfg
}

fn private_rc() -> Rc<u8> {
    Rc::new(0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    pub fn test_arc(val: Arc<u8>) -> u8 {
        *val
    }
}
