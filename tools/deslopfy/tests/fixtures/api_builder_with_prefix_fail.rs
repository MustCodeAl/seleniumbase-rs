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

    pub fn with_timeout(mut self, timeout: u64) -> Self { //~ api-builder-with-prefix: with_timeout
        self.timeout = timeout;
        self
    }

    pub fn with_retries(&mut self, retries: u32) -> &mut Self { //~ api-builder-with-prefix: with_retries
        self.timeout = u64::from(retries);
        self
    }

    pub fn timeout(mut self, timeout: u64) -> Self {
        self.timeout = timeout;
        self
    }
}
