//! Safe scratch and bump arenas built on Rust 1.100's stable [`std::alloc::Allocator`].
//!
//! These wrappers back standard collections (`Vec<T, A>`, `Box<T, A>`) and
//! [`ArenaText`](crate::common::arena::ArenaText) with inline stack buffers
//! ([`ScratchArena`](crate::common::arena::ScratchArena)) or chunked bump
//! sections ([`BumpArena`](crate::common::arena::BumpArena)) without any `unsafe` code in this crate.
//!
//! Use [`ScratchArena`](crate::common::arena::ScratchArena) for short-lived synchronous buffers whose typical size
//! fits on the stack (falling back to the global allocator or a [`BumpArena`](crate::common::arena::BumpArena)
//! if a request overflows). Use [`BumpArena`](crate::common::arena::BumpArena) for unbounded parse trees or
//! multi-step passes whose allocations share a single lifetime and can be freed
//! together.
//!
//! Never hold a [`ScratchArena`](crate::common::arena::ScratchArena) across an `.await` point in an async state
//! machine, because storing a multi-kilobyte inline buffer inside a future
//! inflates the future's frame size. Build scratch data inside a synchronous
//! block before `.await`.

use std::alloc::{Allocator, Global};
use std::fmt;

use stack_allocator::{BumpAllocator, HybridAllocator};

/// Default inline stack capacity (in bytes) for [`ScratchArena`].
pub const DEFAULT_SCRATCH_BYTES: usize = 4 * 1024;

/// Default heap section size (in bytes) for [`BumpArena`].
pub const DEFAULT_ARENA_SECTION_BYTES: usize = 64 * 1024;

/// A stack-first scratch arena that falls back to `F` (default [`Global`]) when full.
///
/// Allocations smaller than the remaining inline capacity of `N` bytes are served
/// directly from the stack buffer with zero heap traffic. Once full, further
/// allocations transparently spill to the fallback allocator.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::arena::ScratchArena;
///
/// let mut scratch = ScratchArena::<512>::new();
/// {
///     let mut items = scratch.vec_with_capacity(4);
///     items.extend_from_slice(&[10_u32, 20, 30, 40]);
///     assert_eq!(items.as_slice(), &[10, 20, 30, 40]);
/// }
/// scratch.reset();
/// assert_eq!(scratch.used_bytes(), 0);
/// ```
pub struct ScratchArena<const N: usize = DEFAULT_SCRATCH_BYTES, F: Allocator = Global> {
    inner: HybridAllocator<N, F>,
}

impl<const N: usize> Default for ScratchArena<N, Global> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> ScratchArena<N, Global> {
    /// Creates an empty stack-backed scratch arena falling back to [`Global`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inner: HybridAllocator::new(Global),
        }
    }
}

impl<const N: usize, F: Allocator> ScratchArena<N, F> {
    /// Creates an empty stack-backed scratch arena that spills into `fallback` when full.
    #[must_use]
    pub const fn with_fallback(fallback: F) -> Self {
        Self {
            inner: HybridAllocator::new(fallback),
        }
    }

    /// Returns a [`Copy`] handle implementing [`std::alloc::Allocator`] backed by this arena.
    #[must_use]
    pub fn allocator(&self) -> impl Allocator + Copy + use<'_, N, F> {
        &self.inner
    }

    /// Creates an empty [`Vec`] backed by this arena.
    #[must_use]
    pub fn vec<T>(&self) -> Vec<T, impl Allocator + Copy + use<'_, N, F, T>> {
        Vec::new_in(&self.inner)
    }

    /// Creates a [`Vec`] backed by this arena with space preallocated for `capacity` elements.
    #[must_use]
    pub fn vec_with_capacity<T>(
        &self,
        capacity: usize,
    ) -> Vec<T, impl Allocator + Copy + use<'_, N, F, T>> {
        Vec::with_capacity_in(capacity, &self.inner)
    }

    /// Allocates `value` in a [`Box`] backed by this arena.
    #[must_use]
    pub fn boxed<T>(&self, value: T) -> Box<T, impl Allocator + Copy + use<'_, N, F, T>> {
        Box::new_in(value, &self.inner)
    }

    /// Creates an empty [`ArenaText`] UTF-8 buffer backed by this arena.
    #[must_use]
    pub fn text(&self) -> ArenaText<impl Allocator + Copy + use<'_, N, F>> {
        ArenaText::new_in(&self.inner)
    }

    /// Creates an [`ArenaText`] buffer preallocated for `capacity` UTF-8 bytes.
    #[must_use]
    pub fn text_with_capacity(
        &self,
        capacity: usize,
    ) -> ArenaText<impl Allocator + Copy + use<'_, N, F>> {
        ArenaText::with_capacity_in(capacity, &self.inner)
    }

    /// Resets the inline stack buffer so subsequent allocations reuse it from byte 0.
    pub fn reset(&mut self) {
        self.inner.reset();
    }

    /// Returns the number of inline stack bytes currently consumed (including alignment padding).
    #[must_use]
    pub fn used_bytes(&self) -> usize {
        self.inner.current_offset()
    }

    /// Returns the inline stack capacity in bytes.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Returns `true` when the inline stack buffer is completely full.
    #[must_use]
    pub fn is_stack_exhausted(&self) -> bool {
        self.inner.is_stack_exhausted()
    }
}

impl<const N: usize, F: Allocator> fmt::Debug for ScratchArena<N, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScratchArena")
            .field("used_bytes", &self.used_bytes())
            .field("capacity", &N)
            .field("stack_exhausted", &self.is_stack_exhausted())
            .finish()
    }
}

/// A chunked bump arena that allocates `SECTION`-byte slabs from [`Global`] and frees them together.
///
/// Calling [`BumpArena::reset`] reclaims every allocation in O(1) while retaining
/// the newest section so repeated passes avoid returning to the system allocator.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::arena::BumpArena;
///
/// let mut arena = BumpArena::<4096>::new();
/// {
///     let mut text = arena.text_with_capacity(32);
///     text.push_str("hello ");
///     text.push_str("arena");
///     assert_eq!(text.as_str(), "hello arena");
/// }
/// arena.reset();
/// assert_eq!(arena.used_bytes(), 0);
/// ```
pub struct BumpArena<const SECTION: usize = DEFAULT_ARENA_SECTION_BYTES> {
    inner: BumpAllocator<SECTION, Global>,
}

impl<const SECTION: usize> Default for BumpArena<SECTION> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const SECTION: usize> BumpArena<SECTION> {
    /// Creates an empty bump arena without allocating any heap section yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inner: BumpAllocator::new(Global),
        }
    }

    /// Returns a [`Copy`] handle implementing [`std::alloc::Allocator`] backed by this arena.
    #[must_use]
    pub fn allocator(&self) -> impl Allocator + Copy + use<'_, SECTION> {
        &self.inner
    }

    /// Creates an empty [`Vec`] backed by this arena.
    #[must_use]
    pub fn vec<T>(&self) -> Vec<T, impl Allocator + Copy + use<'_, SECTION, T>> {
        Vec::new_in(&self.inner)
    }

    /// Creates a [`Vec`] backed by this arena with space preallocated for `capacity` elements.
    #[must_use]
    pub fn vec_with_capacity<T>(
        &self,
        capacity: usize,
    ) -> Vec<T, impl Allocator + Copy + use<'_, SECTION, T>> {
        Vec::with_capacity_in(capacity, &self.inner)
    }

    /// Allocates `value` in a [`Box`] backed by this arena.
    #[must_use]
    pub fn boxed<T>(&self, value: T) -> Box<T, impl Allocator + Copy + use<'_, SECTION, T>> {
        Box::new_in(value, &self.inner)
    }

    /// Creates an empty [`ArenaText`] UTF-8 buffer backed by this arena.
    #[must_use]
    pub fn text(&self) -> ArenaText<impl Allocator + Copy + use<'_, SECTION>> {
        ArenaText::new_in(&self.inner)
    }

    /// Creates an [`ArenaText`] buffer preallocated for `capacity` UTF-8 bytes.
    #[must_use]
    pub fn text_with_capacity(
        &self,
        capacity: usize,
    ) -> ArenaText<impl Allocator + Copy + use<'_, SECTION>> {
        ArenaText::with_capacity_in(capacity, &self.inner)
    }

    /// Reclaims all allocations while keeping the newest heap section for reuse.
    pub fn reset(&mut self) {
        self.inner.reset();
    }

    /// Returns the number of bytes used in the newest section.
    #[must_use]
    pub const fn used_bytes(&self) -> usize {
        self.inner.current_offset()
    }

    /// Returns the number of heap sections currently held by this arena.
    #[must_use]
    pub const fn sections(&self) -> usize {
        self.inner.sections()
    }

    /// Returns the nominal byte capacity of each heap section.
    #[must_use]
    pub const fn section_capacity(&self) -> usize {
        SECTION
    }
}

impl<const SECTION: usize> fmt::Debug for BumpArena<SECTION> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BumpArena")
            .field("used_bytes", &self.used_bytes())
            .field("sections", &self.sections())
            .field("section_capacity", &SECTION)
            .finish()
    }
}

/// A safe UTF-8 text builder backed by a [`std::alloc::Allocator`]-parameterized byte buffer.
///
/// Rust 1.100 stabilizes `Vec<T, A>` before `String<A>`, so [`ArenaText`] provides
/// an arena-backed growable UTF-8 scratch buffer with zero `unsafe` code.
///
/// # Examples
///
/// ```
/// use std::fmt::Write as _;
///
/// use seleniumbase_rs::common::arena::ScratchArena;
///
/// let scratch = ScratchArena::<256>::new();
/// let mut buf = scratch.text();
/// write!(&mut buf, "item-{}", 42).ok();
/// assert_eq!(buf.as_str(), "item-42");
/// ```
pub struct ArenaText<A: Allocator> {
    bytes: Vec<u8, A>,
}

impl<A: Allocator> ArenaText<A> {
    /// Creates an empty text buffer in `alloc`.
    #[must_use]
    pub fn new_in(alloc: A) -> Self {
        Self {
            bytes: Vec::new_in(alloc),
        }
    }

    /// Creates an empty text buffer in `alloc` with room for at least `capacity` bytes.
    #[must_use]
    pub fn with_capacity_in(capacity: usize, alloc: A) -> Self {
        Self {
            bytes: Vec::with_capacity_in(capacity, alloc),
        }
    }

    /// Creates a text buffer in `alloc` initialized with `text`.
    #[must_use]
    pub fn from_str_in(text: &str, alloc: A) -> Self {
        let mut buf = Self::with_capacity_in(text.len(), alloc);
        buf.push_str(text);
        buf
    }

    /// Creates a text buffer in `alloc` populated by formatting `args`.
    #[must_use]
    pub fn from_fmt_in(args: fmt::Arguments<'_>, alloc: A) -> Self {
        let mut buf = Self::new_in(alloc);
        buf.push_fmt(args);
        buf
    }

    /// Appends a UTF-8 string slice to this buffer.
    pub fn push_str(&mut self, text: &str) {
        self.bytes.extend_from_slice(text.as_bytes());
    }

    /// Appends formatted arguments directly into this buffer.
    pub fn push_fmt(&mut self, args: fmt::Arguments<'_>) {
        let _ = fmt::Write::write_fmt(self, args);
    }

    /// Appends a single Unicode scalar value to this buffer.
    pub fn push(&mut self, ch: char) {
        let mut encoded = [0_u8; 4];
        self.push_str(ch.encode_utf8(&mut encoded));
    }

    /// Creates a copy of this buffer using `alloc`.
    #[must_use]
    pub fn clone_in<B: Allocator>(&self, alloc: B) -> ArenaText<B> {
        let mut bytes = Vec::with_capacity_in(self.bytes.len(), alloc);
        bytes.extend_from_slice(&self.bytes);
        ArenaText { bytes }
    }

    /// Truncates the buffer to length 0 while keeping its allocated capacity.
    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    /// Returns the buffer's current byte length.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Returns `true` if the buffer contains zero bytes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Views the buffer's contents as a UTF-8 string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes).unwrap_or_default()
    }

    /// Copies the buffer into an owned global [`String`].
    #[must_use]
    pub fn to_owned_string(&self) -> String {
        self.as_str().to_owned()
    }

    /// Consumes this buffer and returns the underlying UTF-8 byte vector.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8, A> {
        self.bytes
    }
}

impl<A: Allocator> AsRef<str> for ArenaText<A> {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl<A: Allocator> fmt::Write for ArenaText<A> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }

    fn write_char(&mut self, c: char) -> fmt::Result {
        self.push(c);
        Ok(())
    }
}

impl<A: Allocator> fmt::Display for ArenaText<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<A: Allocator> fmt::Debug for ArenaText<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl<A: Allocator> PartialEq<str> for ArenaText<A> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl<A: Allocator> PartialEq<&str> for ArenaText<A> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    #[test]
    fn scratch_arena_serves_stack_and_falls_back_when_full() {
        let mut scratch = ScratchArena::<64>::new();
        assert_eq!(scratch.capacity(), 64);
        assert_eq!(scratch.used_bytes(), 0);
        assert!(!scratch.is_stack_exhausted());

        {
            let mut small = scratch.vec_with_capacity(4);
            small.extend_from_slice(&[1_u32, 2, 3, 4]);
            assert_eq!(small.as_slice(), &[1, 2, 3, 4]);
            assert!(scratch.used_bytes() >= 16);

            // Larger than inline buffer spills safely to Global fallback.
            let mut spilled = scratch.vec_with_capacity(64);
            spilled.extend(0_u64..64);
            assert_eq!(spilled.len(), 64);
            assert_eq!(spilled[63], 63);
        }

        scratch.reset();
        assert_eq!(scratch.used_bytes(), 0);
    }

    #[test]
    fn scratch_arena_with_bump_fallback_spills_into_bump_sections() {
        let mut bump = BumpArena::<256>::new();
        assert_eq!(bump.sections(), 0);
        {
            let scratch = ScratchArena::<32, _>::with_fallback(bump.allocator());
            let first = scratch.boxed([7_u8; 16]);
            assert_eq!(first[0], 7);
            assert_eq!(bump.sections(), 0);

            let spilled = scratch.boxed([9_u8; 64]);
            assert_eq!(spilled[63], 9);
            assert_eq!(bump.sections(), 1);
        }
        bump.reset();
        assert_eq!(bump.used_bytes(), 0);
        assert_eq!(bump.sections(), 1);
    }

    #[test]
    fn arena_text_builds_utf8_without_unsafe() {
        let arena = BumpArena::<1024>::new();
        let mut text = arena.text_with_capacity(32);
        assert!(text.is_empty());
        text.push_str("selector: ");
        text.push('#');
        let written = write!(&mut text, "item-{}", 7);
        assert!(written.is_ok());
        assert_eq!(text, "selector: #item-7");
        assert_eq!(text.len(), "selector: #item-7".len());
        assert_eq!(text.to_owned_string(), "selector: #item-7");

        text.clear();
        assert!(text.is_empty());
        assert_eq!(text.as_str(), "");
    }

    #[test]
    fn debug_implementations_format_cleanly() {
        let scratch = ScratchArena::<128>::new();
        let bump = BumpArena::<512>::new();
        let text = scratch.text();
        assert!(format!("{scratch:?}").contains("ScratchArena"));
        assert!(format!("{bump:?}").contains("BumpArena"));
        assert_eq!(format!("{text:?}"), "\"\"");
    }
}
