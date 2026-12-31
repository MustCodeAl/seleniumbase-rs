//! PDF text extraction, the Rust counterpart of SeleniumBase's `get_pdf_text`.
//!
//! Text comes out of a PDF in three ways, from simplest to most flexible:
//!
//! * [`extract_text_from_file`] and [`extract_text_from_bytes`] return the whole
//!   document's text.
//! * [`extract_text_from_url`] downloads a PDF first.
//! * [`PdfReader`] opens a document once and reads it page by page, with a
//!   password if it has one.
//!
//! PDFs often come from the web, so they are treated as untrusted input: a
//! file the extractor cannot parse is an [`Err`], never a panic, and a
//! download is capped at [`MAX_DOWNLOAD_BYTES`].
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::api::pdf::PdfReader;
//!
//! # fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let reader = PdfReader::open("report.pdf", None)?;
//! println!("{} pages", reader.page_count());
//! let first = reader.page_text(1)?; // pages count from 1
//! assert!(first.contains("Quarterly"));
//! # Ok(())
//! # }
//! ```

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::common::{DOWNLOAD_CONNECT_TIMEOUT, DOWNLOAD_READ_TIMEOUT};
use crate::error::{ErrorKind, SeleniumBaseError};

/// The most bytes [`extract_text_from_url`] will download.
pub const MAX_DOWNLOAD_BYTES: usize = 100 * 1024 * 1024;

/// A PDF opened for reading its text.
///
/// Pages are numbered from 1, as a reader shows them.
pub struct PdfReader {
    document: pdf_oxide::PdfDocument,
    page_count: usize,
}

impl std::fmt::Debug for PdfReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfReader")
            .field("pages", &self.page_count())
            .finish_non_exhaustive()
    }
}

impl PdfReader {
    /// Opens the PDF at `path`.
    ///
    /// `password` is used only if the document is encrypted; an encrypted
    /// document that needs no password opens without one.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if the file cannot be read, and
    /// [`ErrorKind::Pdf`] if it is not a PDF this library can parse,
    /// or is encrypted and `password` is missing or wrong.
    pub fn open<P: AsRef<Path>>(
        path: P,
        password: Option<&str>,
    ) -> Result<Self, SeleniumBaseError> {
        Self::from_bytes(&std::fs::read(path.as_ref())?, password)
    }

    /// Opens a PDF held in memory. See [`open`](Self::open) for `password`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Pdf`] if the bytes are not a PDF this
    /// library can parse, or the document is encrypted and `password` is
    /// missing or wrong.
    pub fn from_bytes(bytes: &[u8], password: Option<&str>) -> Result<Self, SeleniumBaseError> {
        let (document, page_count) = guarded(|| {
            let document = pdf_oxide::PdfDocument::from_bytes(bytes.to_vec())?;
            if document.is_encrypted() {
                let candidate = password.unwrap_or("").as_bytes();
                if !document.authenticate(candidate)? {
                    return Err(pdf_oxide::Error::EncryptedPdf);
                }
            }
            let page_count = document.page_count()?;
            Ok((document, page_count))
        })?;
        Ok(Self {
            document,
            page_count,
        })
    }

    /// The number of pages.
    #[must_use]
    pub const fn page_count(&self) -> usize {
        self.page_count
    }

    /// The text of the whole document.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Pdf`] if a page cannot be read.
    pub fn text(&self) -> Result<String, SeleniumBaseError> {
        guarded(|| {
            let text = self.document.extract_all_text()?;
            Ok(expand_ligatures(&text))
        })
    }

    /// The text of one page, numbered from 1.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Pdf`] if `page` is 0 or past the last
    /// page, or the page cannot be read.
    pub fn page_text(&self, page: usize) -> Result<String, SeleniumBaseError> {
        let count = self.page_count();
        if page == 0 || page > count {
            return Err(SeleniumBaseError::pdf(format!(
                "page {page} does not exist; pages are numbered from 1 and this document has {count}"
            )));
        }
        guarded(|| {
            let text = self.document.extract_text(page - 1)?;
            Ok(expand_ligatures(&text))
        })
    }

    /// The text of every page, in order.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Pdf`] if a page cannot be read.
    pub fn pages(&self) -> Result<Vec<String>, SeleniumBaseError> {
        (1..=self.page_count())
            .map(|page| self.page_text(page))
            .collect()
    }
}

/// Runs a call into the PDF parser and turns its failures into errors.
///
/// The parser has code paths that panic on malformed files (a page tree with
/// no `MediaBox`, for one). A PDF is untrusted input, so a panic there is
/// reported as an error instead of ending the caller's test run.
#[expect(
    clippy::disallowed_methods,
    reason = "a panic in the parser on an untrusted PDF becomes an error, not the end of the run"
)]
fn guarded<T>(work: impl FnOnce() -> Result<T, pdf_oxide::Error>) -> Result<T, SeleniumBaseError> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result.map_err(output_error),
        Err(payload) => {
            let reason = payload
                .downcast_ref::<&str>()
                .map(|message| (*message).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "the parser failed".to_owned());
            Err(SeleniumBaseError::pdf(format!(
                "the PDF could not be read ({reason})"
            )))
        }
    }
}

/// Maps the extractor's error to ours: a file problem stays an I/O error, a
/// bad password is named as one, and everything else is a PDF error.
fn output_error(error: pdf_oxide::Error) -> SeleniumBaseError {
    match error {
        pdf_oxide::Error::Io(error) => SeleniumBaseError::from(error),
        pdf_oxide::Error::EncryptedPdf => SeleniumBaseError::pdf(
            "the PDF is encrypted and the password is missing or wrong".to_owned(),
        ),
        other => SeleniumBaseError::pdf(other.to_string()),
    }
}

/// Writes the typographic ligatures a PDF often stores (`ﬁ`, `ﬂ`, `ﬀ`, `ﬃ`,
/// `ﬄ`, `ﬅ`, `ﬆ`) as the letters they join, so that text found in a page can be
/// searched for as it reads: Chrome prints "fixture" with a single `ﬁ` glyph.
fn expand_ligatures(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{FB00}' => expanded.push_str("ff"),
            '\u{FB01}' => expanded.push_str("fi"),
            '\u{FB02}' => expanded.push_str("fl"),
            '\u{FB03}' => expanded.push_str("ffi"),
            '\u{FB04}' => expanded.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => expanded.push_str("st"),
            other => expanded.push(other),
        }
    }
    expanded
}

/// Extracts text from a PDF file.
///
/// # Errors
///
/// See [`PdfReader::open`].
pub fn extract_text_from_file<P: AsRef<Path>>(path: P) -> Result<String, SeleniumBaseError> {
    PdfReader::open(path, None)?.text()
}

/// Extracts text from raw PDF bytes.
///
/// # Errors
///
/// See [`PdfReader::from_bytes`].
pub fn extract_text_from_bytes(bytes: &[u8]) -> Result<String, SeleniumBaseError> {
    PdfReader::from_bytes(bytes, None)?.text()
}

/// Downloads the PDF at `url` and extracts its text.
///
/// # Errors
///
/// Returns [`ErrorKind::Download`] if the request fails, the server
/// answers with an error status, the file is larger than
/// [`MAX_DOWNLOAD_BYTES`], or the server cannot be reached within 30 seconds
/// or stops sending for 60 seconds; otherwise see [`PdfReader::from_bytes`].
fn pdf_http_client(
    download_err: &impl Fn(String) -> SeleniumBaseError,
) -> Result<&'static reqwest::Client, SeleniumBaseError> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> =
        std::sync::OnceLock::new();
    let result = CLIENT.get_or_init(|| {
        crate::install_tls_provider();
        reqwest::Client::builder()
            .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
            .read_timeout(DOWNLOAD_READ_TIMEOUT)
            .build()
            .map_err(|error| format!("{error:#}"))
    });
    match result {
        Ok(client) => Ok(client),
        Err(reason) => Err(download_err(reason.clone())),
    }
}

/// Downloads a PDF over HTTP(S) (up to 64 MiB) and extracts its text.
///
/// # Errors
///
/// Returns `ErrorKind::Download` if the request fails, responds with a non-success
/// status, or exceeds the 64 MiB size limit, or an extraction error if the payload
/// is not a valid PDF.
pub async fn extract_text_from_url(url: &str) -> Result<String, SeleniumBaseError> {
    let download_err = |reason: String| {
        SeleniumBaseError::from(ErrorKind::Download {
            url: url.to_owned(),
            reason,
        })
    };
    let client = pdf_http_client(&download_err)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| download_err(format!("{error:#}")).with_source(error))?;
    if !response.status().is_success() {
        return Err(download_err(format!(
            "the server answered {}",
            response.status()
        )));
    }
    let initial_cap = response
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(MAX_DOWNLOAD_BYTES));
    let mut bytes = Vec::with_capacity(initial_cap);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| download_err(format!("{error:#}")).with_source(error))?
    {
        if bytes.len() + chunk.len() > MAX_DOWNLOAD_BYTES {
            return Err(download_err(format!(
                "the file is larger than {MAX_DOWNLOAD_BYTES} bytes"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }
    extract_text_from_bytes(&bytes)
}

/// Writes PDF bytes to disk.
///
/// # Errors
///
/// Returns [`ErrorKind::Io`] if the file cannot be written.
pub fn save_pdf_bytes<P: AsRef<Path>>(bytes: &[u8], path: P) -> Result<(), SeleniumBaseError> {
    std::fs::write(path.as_ref(), bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    /// Escapes a PDF literal string inside parentheses.
    fn escape_pdf_literal(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                '\\' | '(' | ')' => {
                    out.push('\\');
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
        out
    }

    /// Minimal pure-Rust PDF 1.4 writer with one page of text per entry of `pages`.
    fn pdf_bytes(pages: &[&str]) -> Vec<u8> {
        let mut bodies: Vec<String> = Vec::with_capacity(3 + pages.len() * 2);
        // 1: Catalog, 2: Pages, 3: Helvetica Font, then per-page (Page, Contents)
        bodies.push("<< /Type /Catalog /Pages 2 0 R >>".to_owned());
        let page_refs: String = (0..pages.len())
            .map(|i| format!("{} 0 R", 4 + i * 2))
            .collect::<Vec<_>>()
            .join(" ");
        bodies.push(format!(
            "<< /Type /Pages /Kids [{page_refs}] /Count {} >>",
            pages.len()
        ));
        bodies.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());
        for (i, text) in pages.iter().enumerate() {
            let page_id = 4 + i * 2;
            let contents_id = page_id + 1;
            bodies.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {contents_id} 0 R >>"
            ));
            let stream = format!(
                "BT /F1 12 Tf 50 700 Td ({}) Tj ET",
                escape_pdf_literal(text)
            );
            bodies.push(format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ));
        }

        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::with_capacity(bodies.len() + 1);
        offsets.push(0usize);
        for (idx, body) in bodies.iter().enumerate() {
            offsets.push(pdf.len());
            let _ = writeln!(pdf, "{} 0 obj\n{body}\nendobj", idx + 1);
        }
        let xref_offset = pdf.len();
        let _ = writeln!(pdf, "xref\n0 {}", offsets.len());
        pdf.push_str("0000000000 65535 f \n");
        for offset in offsets.iter().skip(1) {
            let _ = writeln!(pdf, "{offset:010} 00000 n ");
        }
        let _ = write!(
            pdf,
            "trailer\n<< /Size {} /Root 1 0 R /ID [<0123456789abcdef0123456789abcdef> <0123456789abcdef0123456789abcdef>] >>\nstartxref\n{xref_offset}\n%%EOF\n",
            offsets.len()
        );
        pdf.into_bytes()
    }

    fn write_sample_pdf<P: AsRef<Path>>(path: P) {
        std::fs::write(path, pdf_bytes(&["Hello SeleniumBase"])).expect("write test file");
    }

    #[test]
    fn ligatures_are_written_as_the_letters_they_join() {
        assert_eq!(
            expand_ligatures(
                "Welcome to the \u{FB01}xture, \u{FB02}at \u{FB00} \u{FB03} \u{FB04} \u{FB05}\u{FB06}"
            ),
            "Welcome to the fixture, flat ff ffi ffl stst"
        );
        assert_eq!(expand_ligatures("plain ✓ text"), "plain ✓ text");
    }

    #[test]
    fn extracts_text_from_pdf_bytes() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("sample.pdf");
        write_sample_pdf(&path);

        let bytes = std::fs::read(&path).expect("read file bytes");
        let text = extract_text_from_bytes(&bytes).expect("extract text from bytes should succeed");
        assert!(text.contains("Hello SeleniumBase"));
    }

    #[test]
    fn saves_and_extracts_pdf_text() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let src = dir.path().join("sample.pdf");
        let dst = dir.path().join("copy.pdf");
        write_sample_pdf(&src);

        let bytes = std::fs::read(&src).expect("read file bytes");
        save_pdf_bytes(&bytes, &dst).expect("save pdf bytes should succeed");
        let text = extract_text_from_file(&dst).expect("extract text from file should succeed");
        assert!(text.contains("Hello SeleniumBase"));
    }

    #[test]
    fn a_reader_gives_each_page_on_its_own_counting_from_one() {
        let reader = PdfReader::from_bytes(&pdf_bytes(&["alpha", "bravo", "charlie"]), None)
            .expect("load from bytes");
        assert_eq!(reader.page_count(), 3);
        assert!(
            reader
                .page_text(1)
                .expect("page text should succeed")
                .contains("alpha")
        );
        assert!(
            reader
                .page_text(2)
                .expect("page text should succeed")
                .contains("bravo")
        );
        assert!(
            !reader
                .page_text(2)
                .expect("page text should succeed")
                .contains("alpha")
        );
        assert!(
            reader
                .page_text(3)
                .expect("page text should succeed")
                .contains("charlie")
        );

        let pages = reader.pages().expect("pages should succeed");
        assert_eq!(pages.len(), 3);
        assert!(pages[0].contains("alpha") && pages[2].contains("charlie"));

        let whole = reader.text().expect("read HTTP response text");
        assert!(
            ["alpha", "bravo", "charlie"]
                .iter()
                .all(|word| whole.contains(word))
        );
    }

    #[test]
    fn a_page_that_does_not_exist_is_an_error_that_says_how_many_there_are() {
        let reader =
            PdfReader::from_bytes(&pdf_bytes(&["one", "two"]), None).expect("load from bytes");
        for page in [0, 3, usize::MAX] {
            let error = reader.page_text(page).expect_err("page text should fail");
            assert!(
                matches!(error.kind(), ErrorKind::Pdf(message) if message.contains("has 2")),
                "page {page}: {error:?}"
            );
        }
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_a_pdf_error_and_a_missing_file_is_an_io_error() {
        let garbage = extract_text_from_bytes(b"this is not a pdf at all")
            .expect_err("extract text from bytes should fail");
        assert!(matches!(garbage.kind(), ErrorKind::Pdf(_)), "{garbage:?}");

        let dir = tempfile::tempdir().expect("create temp directory");
        let missing = extract_text_from_file(dir.path().join("nope.pdf"))
            .expect_err("extract text from file should fail");
        assert!(
            matches!(missing.kind(), ErrorKind::Io(e) if e.kind() == std::io::ErrorKind::NotFound),
            "{missing:?}"
        );
    }

    /// A file with a valid structure whose page has no `MediaBox`. The
    /// extractor panics on it.
    fn pdf_without_media_box() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn a_pdf_that_makes_the_parser_panic_is_an_error_not_a_crash() {
        let missing_box = extract_text_from_bytes(&pdf_without_media_box());
        assert!(
            matches!(
                missing_box.as_ref().map_err(SeleniumBaseError::kind),
                Ok(_) | Err(ErrorKind::Pdf(_))
            ),
            "expected a handled result without panicking, got {missing_box:?}"
        );

        let panicked: Result<(), SeleniumBaseError> = guarded(|| panic!("simulated parser panic"));
        assert!(
            matches!(
                panicked.as_ref().map_err(SeleniumBaseError::kind),
                Err(ErrorKind::Pdf(msg)) if msg.contains("simulated parser panic")
            ),
            "expected a PDF error from guarded panic, got {panicked:?}"
        );
    }

    /// The sample document, encrypted with a user password.
    fn encrypted_pdf_bytes(password: &str) -> Vec<u8> {
        let dir = tempfile::tempdir().expect("create temp directory for encrypted pdf");
        let path = dir.path().join("encrypted.pdf");
        let mut builder = pdf_oxide::writer::DocumentBuilder::new();
        builder
            .page(pdf_oxide::writer::PageSize::A4)
            .at(72.0, 700.0)
            .text("secret words")
            .done();
        builder
            .save_encrypted(&path, password, "owner")
            .expect("save encrypted sample pdf");
        std::fs::read(&path).expect("read encrypted sample pdf")
    }

    #[test]
    fn an_encrypted_pdf_opens_with_its_password_and_says_so_without_it() {
        let bytes = encrypted_pdf_bytes("hunter2");

        let reader = PdfReader::from_bytes(&bytes, Some("hunter2")).expect("load from bytes");
        assert!(
            reader
                .text()
                .expect("read HTTP response text")
                .contains("secret words")
        );

        for wrong in [None, Some("wrong")] {
            let error = PdfReader::from_bytes(&bytes, wrong)
                .expect_err("PdfReader::from_bytes should fail");
            assert!(
                matches!(error.kind(), ErrorKind::Pdf(message) if message.contains("password")),
                "{wrong:?}: {error:?}"
            );
        }
    }

    #[test]
    fn a_password_given_for_a_pdf_that_needs_none_is_ignored() {
        let reader =
            PdfReader::from_bytes(&pdf_bytes(&["plain"]), Some("unused")).expect("load from bytes");
        assert!(
            reader
                .text()
                .expect("read HTTP response text")
                .contains("plain")
        );
    }

    /// Serves `body` once on a loopback port, and returns the URL.
    fn serve_once(status: &'static str, body: Vec<u8>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind test TCP listener");
        let address = listener.local_addr().expect("read local socket address");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0_u8; 1024];
                let _ = stream.read(&mut buffer);
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                if let Err(error) = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body))
                {
                    tracing::debug!(%error, "mock PDF server write failed");
                }
            }
        });
        format!("http://{address}/report.pdf")
    }

    #[tokio::test]
    async fn text_can_be_extracted_from_a_url() {
        let url = serve_once("200 OK", pdf_bytes(&["from the web"]));
        let text = extract_text_from_url(&url)
            .await
            .expect("extract text from url should succeed");
        assert!(text.contains("from the web"));
    }

    #[tokio::test]
    async fn a_failing_download_is_a_download_error_naming_the_url() {
        let url = serve_once("404 Not Found", b"nothing".to_vec());
        let error = extract_text_from_url(&url)
            .await
            .expect_err("extract text from url should fail");
        assert!(
            matches!(error.kind(), ErrorKind::Download{ url: u, reason } if *u == url && reason.contains("404")),
            "{error:?}"
        );
    }
}
