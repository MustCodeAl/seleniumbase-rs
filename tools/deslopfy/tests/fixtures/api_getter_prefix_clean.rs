//@ rules: api-getter-prefix
//@ file: src/api/example.rs

pub fn text() -> String {
    String::new()
}

pub async fn title() -> String {
    String::new()
}

pub trait Reader {
    fn value(&self) -> &str;
}

pub(crate) fn get_internal() {}

#[cfg(test)]
mod tests {
    pub fn get_fixture() {}
}

//@ file: crates/cli/src/main.rs
pub fn get_cli_arg() {}
