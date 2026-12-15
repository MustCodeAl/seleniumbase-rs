//@ rules: api-builder-with-prefix
//@ file: src/browser/config.rs

pub struct BrowserConfigBuilder {
    timeout: u64,
}

impl BrowserConfigBuilder {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            timeout: u64::try_from(cap).unwrap_or(10),
        }
    }

    pub fn timeout(mut self, timeout: u64) -> Self {
        self.timeout = timeout;
        self
    }
}

pub struct Session;

impl Session {
    pub fn with_context(self) -> Self {
        self
    }
}
