//@ rules: api-getter-prefix
//@ file: src/api/example.rs

pub fn get_text() -> String { //~ api-getter-prefix: get_text
    String::new()
}

pub async fn get_title() -> String { //~ api-getter-prefix: get_title
    String::new()
}

pub trait Reader {
    fn get_value(&self) -> &str; //~ api-getter-prefix: get_value
}

pub(crate) fn get_internal() {}

fn get_private() {}

#[doc(hidden)]
pub fn get_hidden_compat() {}

#[cfg(test)]
mod tests {
    pub fn get_test_value() {}
}
