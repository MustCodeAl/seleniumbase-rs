use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

#[cfg(test)]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;

#[derive(Debug)]
pub(crate) struct CryptoFailure(pub(crate) ring::error::Unspecified);

impl std::fmt::Display for CryptoFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for CryptoFailure {}

fn crypto_error(context: &str, error: ring::error::Unspecified) -> SeleniumBaseError {
    SeleniumBaseError::unsupported(context).with_source(CryptoFailure(error))
}

#[doc(inline)]
pub use super::obfuscate::{xor_deobfuscate, xor_obfuscate};

/// Encrypts `plaintext` with AES-256-GCM under the raw 32-byte `key` and a random nonce.
/// Encrypts `plaintext` with AES-256-GCM using a raw 32-byte key.
///
/// The result is the Base64 of the 12-byte nonce, the ciphertext and its tag. To encrypt under a
/// passphrase, use [`encrypt_with_passphrase`].
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `key` is not 32 bytes, and
/// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the key or the random number generator cannot be used.
pub fn aes_encrypt(plaintext: &str, key: &[u8]) -> Result<String, SeleniumBaseError> {
    let key: &[u8; 32] = key.try_into().map_err(|error| {
        SeleniumBaseError::invalid_config("AES key must be 32 bytes".to_string()).with_source(error)
    })?;
    let unbound =
        UnboundKey::new(&AES_256_GCM, key).map_err(|e| crypto_error("AES key setup failed", e))?;
    let key = LessSafeKey::new(unbound);
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut nonce_bytes)
        .map_err(|e| crypto_error("rng failed", e))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.as_bytes().to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|e| crypto_error("encryption failed", e))?;
    let mut output = nonce_bytes.to_vec();
    output.extend_from_slice(&in_out);
    Ok(base64::engine::general_purpose::STANDARD.encode(&output))
}

/// Decrypts what [`aes_encrypt`] made under the same raw 32-byte `key`.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `key` is not 32 bytes, `ciphertext` is not
/// Base64 or is too short, or the result is not UTF-8, and [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if
/// the key is wrong or the data was modified.
pub fn aes_decrypt(ciphertext: &str, key: &[u8]) -> Result<String, SeleniumBaseError> {
    let key: &[u8; 32] = key.try_into().map_err(|error| {
        SeleniumBaseError::invalid_config("AES key must be 32 bytes".to_string()).with_source(error)
    })?;
    let data = base64::engine::general_purpose::STANDARD
        .decode(ciphertext)
        .map_err(|e| SeleniumBaseError::invalid_config("bad base64").with_source(e))?;
    if data.len() < 12 {
        return Err(SeleniumBaseError::invalid_config(
            "ciphertext too short".to_string(),
        ));
    }
    let (nonce_bytes, cipher) = data.split_at(12);
    let nonce_bytes: [u8; 12] = nonce_bytes.try_into().map_err(|error| {
        SeleniumBaseError::invalid_config("ciphertext too short".to_string()).with_source(error)
    })?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let unbound =
        UnboundKey::new(&AES_256_GCM, key).map_err(|e| crypto_error("AES key setup failed", e))?;
    let key = LessSafeKey::new(unbound);
    let mut in_out = cipher.to_vec();
    let plain = key
        .open_in_place(nonce, Aad::empty(), &mut in_out)
        .map_err(|e| crypto_error("decryption failed", e))?;
    String::from_utf8(plain.to_vec())
        .map_err(|e| SeleniumBaseError::invalid_config("invalid utf8").with_source(e))
}

/// Prefix that marks a token made by [`encrypt_with_passphrase`], so the format
/// can change later without old tokens becoming ambiguous.
const TOKEN_PREFIX: &str = "sbenc2:";

/// Bytes of the random salt of a token and of the profile vault.
pub(crate) const SALT_LEN: usize = 16;

/// Key derivation for legacy v1 tokens and vaults: PBKDF2-HMAC-SHA256 over `passphrase` and
/// `salt` with `iterations` rounds. It is wiped when it is dropped.
///
/// New tokens and profile vaults use argon2id instead.
pub(crate) fn derive_key(
    passphrase: &str,
    salt: &[u8],
    iterations: u32,
) -> Result<Zeroizing<[u8; 32]>, SeleniumBaseError> {
    let iterations = std::num::NonZeroU32::new(iterations).ok_or_else(|| {
        SeleniumBaseError::invalid_config("iterations must be non-zero".to_string())
    })?;
    let mut key = Zeroizing::new([0_u8; 32]);
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        iterations,
        salt,
        passphrase.as_bytes(),
        &mut key[..],
    );
    Ok(key)
}

/// The start of a token of the first format, which [`decrypt_with_passphrase`] still reads and
/// nothing writes any more: PBKDF2-HMAC-SHA256 in place of argon2id, as
/// `sbenc1:<iterations>:<salt>:<nonce and ciphertext>`.
const LEGACY_PREFIX: &str = "sbenc1:";

/// The magic every token format starts with, followed by the format version and a colon.
const TOKEN_MAGIC: &str = "sbenc";

/// The format version [`encrypt_with_passphrase`] writes.
const TOKEN_VERSION: u32 = 2;

/// The most PBKDF2 iterations a token of the first format may ask for. A token is untrusted
/// input, and this is the work it demands of the reader.
const LEGACY_MAX_ITERATIONS: u32 = 10_000_000;

/// Bytes of the AES-GCM nonce.
pub(crate) const NONCE_LEN: usize = 12;

/// Bytes of the AES-GCM tag, which ends the ciphertext.
pub(crate) const TAG_LEN: usize = 16;

/// Bytes of a token's costs and salt: the part of its header that is authenticated.
const COSTS_AND_SALT_LEN: usize = 8 + SALT_LEN;

/// Bytes of a token's header, before the ciphertext: the costs, the salt and the nonce.
const HEADER_LEN: usize = COSTS_AND_SALT_LEN + NONCE_LEN;

/// The argon2id memory cost of a new token or profile vault, in KiB: 19 MiB.
///
/// The three argon2id costs are OWASP's minimum configuration: "Use Argon2id with a minimum
/// configuration of 19 MiB of memory, an iteration count of 2, and 1 degree of parallelism."
/// (Password Storage Cheat Sheet,
/// <https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html#argon2id>)
pub(crate) const ARGON2ID_MEMORY_KIB: u32 = 19 * 1024;

/// The argon2id passes (the time cost) of a new token or profile vault; the source is [`ARGON2ID_MEMORY_KIB`]'s.
pub(crate) const ARGON2ID_PASSES: u32 = 2;

/// The argon2id lanes (the parallelism) of every token; the source is [`ARGON2ID_MEMORY_KIB`]'s.
const ARGON2ID_LANES: u32 = 1;

/// The argon2id costs a token is made with. They travel in its header, so a reader needs no
/// setting and the costs can change without a new format version. The parallelism is always
/// [`ARGON2ID_LANES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TokenCost {
    /// Memory, in KiB.
    memory_kib: u32,
    /// Passes over the memory.
    passes: u32,
}

impl TokenCost {
    /// What a new token costs: OWASP's minimum.
    const DEFAULT: Self = Self {
        memory_kib: ARGON2ID_MEMORY_KIB,
        passes: ARGON2ID_PASSES,
    };
    /// The least memory argon2 takes: 8 KiB for each lane.
    const MIN_MEMORY_KIB: u32 = 8 * ARGON2ID_LANES;
    /// The most memory a token may ask of its reader, in KiB: 64 MiB.
    const MAX_MEMORY_KIB: u32 = 64 * 1024;
    /// The most passes a token may ask of its reader.
    const MAX_PASSES: u32 = 8;

    /// Whether a reader may derive a key at this cost. A token is untrusted input and its costs
    /// are work and memory it demands of the reader, so they are checked before any is spent.
    fn is_allowed(self) -> bool {
        (Self::MIN_MEMORY_KIB..=Self::MAX_MEMORY_KIB).contains(&self.memory_kib)
            && (1..=Self::MAX_PASSES).contains(&self.passes)
    }
}

/// The error of a text that is not a token this module made.
fn not_a_token() -> SeleniumBaseError {
    SeleniumBaseError::invalid_config("not a token made by `sbrs encrypt`".to_string())
}

/// Why `token`, which starts with neither known prefix, is refused.
fn refusal_of(token: &str) -> SeleniumBaseError {
    let newer = token
        .strip_prefix(TOKEN_MAGIC)
        .and_then(|rest| rest.split_once(':'))
        .and_then(|(version, _)| version.parse::<u32>().ok())
        .is_some_and(|version| version > TOKEN_VERSION);
    if newer {
        SeleniumBaseError::invalid_config(format!(
            "this token is in a format newer than the format {TOKEN_VERSION} this \
             seleniumbase-rs reads: upgrade seleniumbase-rs"
        ))
    } else {
        not_a_token()
    }
}

/// Derives a 32-byte key with bounded Argon2id parameters, wiped when it is dropped.
#[cfg(feature = "turso")]
pub(crate) fn derive_argon2id_key(
    passphrase: &str,
    salt: &[u8],
    memory_kib: u32,
    passes: u32,
) -> Result<Zeroizing<[u8; 32]>, SeleniumBaseError> {
    let cost = TokenCost { memory_kib, passes };
    if !cost.is_allowed() {
        return Err(SeleniumBaseError::database(
            "the vault's argon2id work factor is out of range".to_owned(),
        ));
    }
    token_key(passphrase, salt, cost)
}

/// The token key: argon2id over `passphrase` and `salt` at `cost`, wiped when it is dropped.
fn token_key(
    passphrase: &str,
    salt: &[u8],
    cost: TokenCost,
) -> Result<Zeroizing<[u8; 32]>, SeleniumBaseError> {
    let params = argon2::Params::new(cost.memory_kib, cost.passes, ARGON2ID_LANES, Some(32))
        .map_err(|error| SeleniumBaseError::invalid_config("argon2id costs").with_source(error))?;
    let kdf = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = Zeroizing::new([0_u8; 32]);
    kdf.hash_password_into(passphrase.as_bytes(), salt, &mut key[..])
        .map_err(|error| SeleniumBaseError::invalid_config("argon2id failed").with_source(error))?;
    Ok(key)
}

/// The AES-256-GCM key for the 32 bytes of `key`.
fn sealing_key(key: &[u8; 32]) -> Result<LessSafeKey, SeleniumBaseError> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|e| crypto_error("AES key setup failed", e))
}

/// The associated data of a token: its prefix, costs and salt, so a changed header fails like a
/// changed ciphertext.
fn associated_data(costs_and_salt: &[u8]) -> Vec<u8> {
    [TOKEN_PREFIX.as_bytes(), costs_and_salt].concat()
}

/// Opens `sealed` (ciphertext and tag) with `key`, `nonce` and `aad`, and returns the text.
///
/// The buffer the plaintext is opened in is wiped when it is dropped.
fn open_text(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    sealed: &[u8],
) -> Result<String, SeleniumBaseError> {
    let mut buffer = Zeroizing::new(sealed.to_vec());
    let plain = sealing_key(key)?
        .open_in_place(
            Nonce::assume_unique_for_key(*nonce),
            Aad::from(aad),
            &mut buffer[..],
        )
        .map_err(|error| {
            SeleniumBaseError::authentication(
                "the passphrase is wrong, or the token was modified".to_owned(),
            )
            .with_source(CryptoFailure(error))
        })?;
    std::str::from_utf8(plain)
        .map(str::to_owned)
        .map_err(|error| {
            SeleniumBaseError::invalid_config("the token does not hold text".to_owned())
                .with_source(error)
        })
}

/// [`encrypt_with_passphrase`] at `cost`; the tests use a cheap one.
fn encrypt_with_cost(
    plaintext: &str,
    passphrase: &str,
    cost: TokenCost,
) -> Result<String, SeleniumBaseError> {
    if passphrase.is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "the passphrase must not be empty".to_string(),
        ));
    }
    if !cost.is_allowed() {
        return Err(SeleniumBaseError::invalid_config(
            "the token costs are outside what a token may ask".to_string(),
        ));
    }
    let rng_failed = |e| crypto_error("rng failed", e);
    let mut salt = [0_u8; SALT_LEN];
    let mut nonce = [0_u8; NONCE_LEN];
    let rng = SystemRandom::new();
    rng.fill(&mut salt).map_err(rng_failed)?;
    rng.fill(&mut nonce).map_err(rng_failed)?;

    let mut body = Vec::with_capacity(HEADER_LEN + plaintext.len() + TAG_LEN);
    body.extend_from_slice(&cost.memory_kib.to_be_bytes());
    body.extend_from_slice(&cost.passes.to_be_bytes());
    body.extend_from_slice(&salt);
    let aad = associated_data(&body);
    body.extend_from_slice(&nonce);

    let key = token_key(passphrase, &salt, cost)?;
    // Sized so that appending the tag does not reallocate and leave a copy of the text behind.
    let mut sealed = Zeroizing::new(Vec::with_capacity(plaintext.len() + TAG_LEN));
    sealed.extend_from_slice(plaintext.as_bytes());
    sealing_key(&key)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(aad.as_slice()),
            &mut *sealed,
        )
        .map_err(|e| crypto_error("encryption failed", e))?;
    body.extend_from_slice(&sealed);
    Ok(format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(&body)))
}

/// Decrypts what follows [`TOKEN_PREFIX`]: the URL-safe base64 of a token's body.
fn decrypt_current(encoded: &str, passphrase: &str) -> Result<String, SeleniumBaseError> {
    let body = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|error| not_a_token().with_source(error))?;
    let (costs_and_salt, rest) = body
        .split_at_checked(COSTS_AND_SALT_LEN)
        .ok_or_else(not_a_token)?;
    let (memory, rest_of_costs) = costs_and_salt
        .split_first_chunk::<4>()
        .ok_or_else(not_a_token)?;
    let (passes, salt) = rest_of_costs
        .split_first_chunk::<4>()
        .ok_or_else(not_a_token)?;
    let (nonce, sealed) = rest
        .split_first_chunk::<NONCE_LEN>()
        .filter(|(_, sealed)| sealed.len() >= TAG_LEN)
        .ok_or_else(not_a_token)?;
    let cost = TokenCost {
        memory_kib: u32::from_be_bytes(*memory),
        passes: u32::from_be_bytes(*passes),
    };
    // Before any memory is allocated or time spent: the costs come from the token.
    if !cost.is_allowed() {
        return Err(SeleniumBaseError::invalid_config(
            "this token asks for key-derivation costs a token may not have: 8 KiB to 64 MiB and \
             1 to 8 passes"
                .to_string(),
        ));
    }
    let key = token_key(passphrase, salt, cost)?;
    open_text(&key, nonce, &associated_data(costs_and_salt), sealed)
}

/// Decrypts what follows [`LEGACY_PREFIX`]: `<iterations>:<salt>:<nonce and ciphertext>`.
fn decrypt_legacy(rest: &str, passphrase: &str) -> Result<String, SeleniumBaseError> {
    let mut parts = rest.splitn(3, ':');
    let iterations: u32 = parts
        .next()
        .and_then(|n| n.parse().ok())
        .ok_or_else(not_a_token)?;
    let salt = parts
        .next()
        .and_then(|salt| base64::engine::general_purpose::STANDARD.decode(salt).ok())
        .ok_or_else(not_a_token)?;
    let sealed = parts
        .next()
        .and_then(|sealed| {
            base64::engine::general_purpose::STANDARD
                .decode(sealed)
                .ok()
        })
        .ok_or_else(not_a_token)?;
    // A token is untrusted input: refuse a work factor that would hang the caller.
    if !(1..=LEGACY_MAX_ITERATIONS).contains(&iterations) {
        return Err(not_a_token());
    }
    let (nonce, cipher) = sealed
        .split_first_chunk::<NONCE_LEN>()
        .filter(|(_, cipher)| cipher.len() >= TAG_LEN)
        .ok_or_else(not_a_token)?;
    let key = derive_key(passphrase, &salt, iterations)?;
    open_text(&key, nonce, &[], cipher)
}

/// Encrypts `plaintext` with AES-256-GCM under a key that argon2id derives from `passphrase`.
///
/// The key comes from argon2id at OWASP's minimum cost (19 MiB, 2 passes, one lane)
/// with a fresh random salt, so the same text encrypts differently each time, and a wrong
/// passphrase or a modified token fails to decrypt rather than yielding garbage. The token is
/// `sbenc2:` followed by the URL-safe base64, without padding, of the costs, the salt, the
/// nonce and the ciphertext with its tag, all printable; the prefix, the costs and the salt are
/// authenticated with the ciphertext.
///
/// This is not compatible with Python SeleniumBase's `sbrs encrypt`, which is
/// a reversible obfuscation with a fixed key. [`decrypt_with_passphrase`] still reads the
/// `sbenc1:` tokens (PBKDF2-HMAC-SHA256) that earlier releases wrote; nothing writes them now.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for an empty passphrase.
pub fn encrypt_with_passphrase(
    plaintext: &str,
    passphrase: &str,
) -> Result<String, SeleniumBaseError> {
    encrypt_with_cost(plaintext, passphrase, TokenCost::DEFAULT)
}

/// Decrypts a token made by [`encrypt_with_passphrase`].
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if the token is malformed, is in a format newer
/// than this one, or asks for more key-derivation work than a token may (more than 64 MiB or 8
/// passes; more than 10,000,000 PBKDF2 iterations in the first format), all before any key is
/// derived; and
/// [`ErrorKind::Authentication`](crate::ErrorKind::Authentication) if the passphrase is wrong or the token was modified.
pub fn decrypt_with_passphrase(token: &str, passphrase: &str) -> Result<String, SeleniumBaseError> {
    let token = token.trim();
    if let Some(encoded) = token.strip_prefix(TOKEN_PREFIX) {
        decrypt_current(encoded, passphrase)
    } else if let Some(rest) = token.strip_prefix(LEGACY_PREFIX) {
        decrypt_legacy(rest, passphrase)
    } else {
        Err(refusal_of(token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cheapest costs argon2 takes: the tests make many tokens, and none needs the work of a
    /// real one.
    const CHEAP: TokenCost = TokenCost {
        memory_kib: 8,
        passes: 1,
    };

    /// The bytes behind a token of the current format: its header and its ciphertext.
    fn body_of(token: &str) -> Vec<u8> {
        let encoded = token
            .strip_prefix(TOKEN_PREFIX)
            .expect("expected prefix should match");
        URL_SAFE_NO_PAD.decode(encoded).expect("decode payload")
    }

    /// A token of the current format with the body `body`.
    fn token_of(body: &[u8]) -> String {
        format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(body))
    }

    /// A token of the first format, made as the first release of `sbrs encrypt` made it:
    /// PBKDF2-HMAC-SHA256 over a salt, then AES-256-GCM with a random nonce.
    fn legacy_token(plaintext: &str, passphrase: &str, iterations: u32) -> String {
        let salt = [7_u8; SALT_LEN];
        let key = derive_key(passphrase, &salt, iterations).expect("derive key should succeed");
        let sealed = aes_encrypt(plaintext, &key[..]).expect("aes encrypt should succeed");
        let salt = base64::engine::general_purpose::STANDARD.encode(salt);
        format!("{LEGACY_PREFIX}{iterations}:{salt}:{sealed}")
    }

    #[test]
    fn xor_round_trip() {
        let key = "secret";
        let text = "hello world";
        let encoded = xor_obfuscate(text, key);
        assert_ne!(encoded, text);
        let decoded = xor_deobfuscate(&encoded, key).expect("xor deobfuscate should succeed");
        assert_eq!(decoded, text);
    }

    #[test]
    fn xor_deobfuscate_rejects_bad_base64() {
        let result = xor_deobfuscate("not-base64!!!", "key");
        assert!(result.is_err());
    }

    #[test]
    fn aes_round_trip() {
        let key = b"0123456789abcdef0123456789abcdef";
        let text = "selenium base secret";
        let encrypted = aes_encrypt(text, key).expect("aes encrypt should succeed");
        assert_ne!(encrypted, text);
        let decrypted = aes_decrypt(&encrypted, key).expect("aes decrypt should succeed");
        assert_eq!(decrypted, text);
    }

    #[test]
    fn aes_requires_32_byte_key() {
        let result = aes_encrypt("x", b"short");
        assert!(matches!(
            result.as_ref().map_err(SeleniumBaseError::kind),
            Err(ErrorKind::InvalidConfig(_))
        ));
    }

    #[test]
    fn aes_decrypt_rejects_tampered_data() {
        let key = b"0123456789abcdef0123456789abcdef";
        let encrypted = aes_encrypt("message", key).expect("aes encrypt should succeed");
        let mut tampered = encrypted.into_bytes();
        tampered[15] = tampered[15].wrapping_add(1);
        let result = aes_decrypt(std::str::from_utf8(&tampered).expect("decode UTF-8"), key);
        assert!(result.is_err());
    }

    #[test]
    fn a_token_round_trips_and_two_encryptions_of_one_text_differ() {
        let a = encrypt_with_cost("s3cret pa55word", "correct horse", CHEAP)
            .expect("encrypt with cost should succeed");
        let b = encrypt_with_cost("s3cret pa55word", "correct horse", CHEAP)
            .expect("encrypt with cost should succeed");
        assert_ne!(a, b, "a fresh salt and nonce make every token different");
        assert_eq!(
            decrypt_with_passphrase(&a, "correct horse")
                .expect("decrypt with passphrase should succeed"),
            "s3cret pa55word"
        );
        assert_eq!(
            decrypt_with_passphrase(&b, "correct horse")
                .expect("decrypt with passphrase should succeed"),
            "s3cret pa55word"
        );
    }

    #[test]
    fn a_token_is_the_magic_the_version_and_url_safe_base64() {
        let text = "h\u{e9}llo";
        let token =
            encrypt_with_cost(text, "pass", CHEAP).expect("encrypt with cost should succeed");
        let encoded = token
            .strip_prefix("sbenc2:")
            .expect("the magic and the version");
        assert!(!encoded.contains(['+', '/', '=']), "{token}");
        assert_eq!(body_of(&token).len(), HEADER_LEN + text.len() + TAG_LEN);
    }

    #[test]
    fn a_token_carries_owasps_argon2id_cost_by_default() {
        // The one real 19 MiB derivation of these tests.
        let token =
            encrypt_with_passphrase("x", "pass").expect("encrypt with passphrase should succeed");
        let body = body_of(&token);
        assert_eq!(body[..4], 19_456_u32.to_be_bytes());
        assert_eq!(body[4..8], 2_u32.to_be_bytes());
        assert_eq!(
            decrypt_with_passphrase(&token, "pass")
                .expect("decrypt with passphrase should succeed"),
            "x"
        );
    }

    #[test]
    fn the_default_cost_is_the_argon2_crates_own_default() {
        assert_eq!(
            TokenCost::DEFAULT.memory_kib,
            argon2::Params::DEFAULT_M_COST
        );
        assert_eq!(TokenCost::DEFAULT.passes, argon2::Params::DEFAULT_T_COST);
        assert_eq!(ARGON2ID_LANES, argon2::Params::DEFAULT_P_COST);
    }

    #[test]
    fn the_wrong_passphrase_is_an_authentication_error() {
        let token =
            encrypt_with_cost("hello", "right", CHEAP).expect("encrypt with cost should succeed");
        assert!(matches!(
            decrypt_with_passphrase(&token, "wrong").map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::Authentication(_))
        ));
    }

    #[test]
    fn a_change_anywhere_in_the_token_is_refused() {
        let token =
            encrypt_with_cost("message", "pass", CHEAP).expect("encrypt with cost should succeed");
        let body = body_of(&token);
        let refused = |changed: &[u8]| {
            matches!(
                decrypt_with_passphrase(&token_of(changed), "pass")
                    .map_err(SeleniumBaseError::into_kind),
                Err(ErrorKind::Authentication(_))
            )
        };
        // One bit of the salt, the nonce, the ciphertext and the tag.
        for index in [8, 24, HEADER_LEN, body.len() - 1] {
            let mut changed = body.clone();
            changed[index] ^= 1;
            assert!(refused(&changed), "byte {index}");
        }
        // One pass more is an allowed cost, but another key.
        let mut changed = body.clone();
        changed[7] = 2;
        assert!(refused(&changed), "the costs are part of the key");
        // A token cut short or with a byte added.
        assert!(refused(&body[..body.len() - 1]), "cut short");
        let mut longer = body.clone();
        longer.push(0);
        assert!(refused(&longer), "a byte added");
    }

    #[test]
    fn a_token_of_the_first_format_still_decrypts() {
        let token = legacy_token("old secret", "correct horse", 1_000);
        assert!(token.starts_with("sbenc1:1000:"));
        assert_eq!(
            decrypt_with_passphrase(&token, "correct horse")
                .expect("decrypt with passphrase should succeed"),
            "old secret"
        );
        assert_eq!(
            decrypt_with_passphrase(&format!("  {token}\n"), "correct horse")
                .expect("decrypt with passphrase should succeed"),
            "old secret",
            "the whitespace around a pasted token is ignored"
        );
    }

    #[test]
    fn a_token_of_the_first_format_keeps_its_wrong_passphrase_and_tamper_checks() {
        let token = legacy_token("hello", "right", 1_000);
        assert!(matches!(
            decrypt_with_passphrase(&token, "wrong").map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::Authentication(_))
        ));
        let (head, sealed) = token
            .rsplit_once(':')
            .expect("expected delimiter should be present");
        let mut bytes = sealed.as_bytes().to_vec();
        bytes[10] = if bytes[10] == b'A' { b'B' } else { b'A' };
        let tampered = format!("{head}:{}", String::from_utf8(bytes).expect("decode UTF-8"));
        assert!(matches!(
            decrypt_with_passphrase(&tampered, "right").map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::Authentication(_))
        ));
    }

    #[test]
    fn a_token_kept_from_the_first_format_still_decrypts() {
        // Written once by the first format's code ("hunter2", the passphrase "correct horse",
        // 1,000 iterations) and kept as it was, so that reading it cannot drift unnoticed.
        const KEPT: &str =
            "sbenc1:1000:BwcHBwcHBwcHBwcHBwcHBw==:llYNJRdwC3uS4ciQmL77K2zlUrjP4URT8iB/NqXsptcn5ZU=";
        assert_eq!(
            decrypt_with_passphrase(KEPT, "correct horse")
                .expect("decrypt with passphrase should succeed"),
            "hunter2"
        );
        assert!(matches!(
            decrypt_with_passphrase(KEPT, "correct house").map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::Authentication(_))
        ));
    }

    #[test]
    fn a_token_of_a_newer_format_is_refused() {
        let error = decrypt_with_passphrase("sbenc3:AAAA", "x")
            .expect_err("decrypt with passphrase should fail");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(message) if message.contains("newer")),
            "{error:?}"
        );
    }

    #[test]
    fn malformed_tokens_are_refused_before_any_key_is_derived() {
        let short = token_of(&[0; 20]);
        let no_tag = token_of(&[0; HEADER_LEN + TAG_LEN - 1]);
        for bad in [
            "",
            "plain text",
            "sbenc",
            "sbenc0:AAAA",
            "other:AAAA",
            "sbenc2",
            "sbenc2:",
            "sbenc2:!!!",
            short.as_str(),
            no_tag.as_str(),
            "sbenc1",
            "sbenc1:abc:AAAA:BBBB",
            "sbenc1:1000:!!!:BBBB",
            "sbenc1:1000:AAAA",
            "sbenc1:1000:AAAA:!!!!",
            "sbenc1:1000:AAAA:AAAA",
        ] {
            assert!(
                matches!(
                    decrypt_with_passphrase(bad, "x").map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_token_cannot_ask_for_unbounded_work() {
        let with_costs = |memory: u32, passes: u32| {
            let mut body = Vec::new();
            body.extend_from_slice(&memory.to_be_bytes());
            body.extend_from_slice(&passes.to_be_bytes());
            body.extend_from_slice(&[0; SALT_LEN + NONCE_LEN + TAG_LEN]);
            token_of(&body)
        };
        // Memory of 4 GiB would be allocated before anything is checked if the bound came after.
        for (memory, passes) in [
            (u32::MAX, 2),
            (TokenCost::MIN_MEMORY_KIB - 1, 2),
            (TokenCost::MAX_MEMORY_KIB + 1, 2),
            (8, 0),
            (8, TokenCost::MAX_PASSES + 1),
        ] {
            assert!(
                matches!(
                    decrypt_with_passphrase(&with_costs(memory, passes), "x")
                        .map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "{memory} KiB and {passes} passes"
            );
        }
        // The first format's iteration count is bounded too.
        let sealed = base64::engine::general_purpose::STANDARD.encode([0_u8; NONCE_LEN + TAG_LEN]);
        let salt = base64::engine::general_purpose::STANDARD.encode([0_u8; SALT_LEN]);
        for iterations in [0, LEGACY_MAX_ITERATIONS + 1, 4_000_000_000] {
            let hostile = format!("{LEGACY_PREFIX}{iterations}:{salt}:{sealed}");
            assert!(
                matches!(
                    decrypt_with_passphrase(&hostile, "x").map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "{iterations} iterations"
            );
        }
    }

    #[test]
    fn an_empty_passphrase_is_refused() {
        assert!(matches!(
            encrypt_with_passphrase("x", "").map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::InvalidConfig(_))
        ));
    }
}
