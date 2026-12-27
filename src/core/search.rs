//! Bounded literal search and replacement policy.

use regex::{Regex, RegexBuilder};
use ropey::RopeSlice;
use thiserror::Error;

use super::edit::{TextEdit, TextRange};
/// Maximum UTF-8 byte length accepted for one literal query.
pub const MAX_LITERAL_QUERY_BYTES: usize = 16_384;
/// Maximum UTF-8 byte length accepted for one literal replacement.
pub const MAX_LITERAL_REPLACEMENT_BYTES: usize = 16_384;
/// Maximum number of individual changed matches emitted as per-match edits
/// before collapsing into one minimal bounding-span replacement.
pub const MAX_PER_MATCH_REPLACE_EDITS: usize = 65_536;
const MAX_COMPILED_PATTERN_BYTES: usize = 4_194_304;
const SEARCH_BLOCK_BYTES: usize = 32 * 1024;
const MAX_DFA_CACHE_BYTES: usize = 2_097_152;

/// Whether literal matching distinguishes Unicode letter case.
///
/// Matching operates on raw UTF-8 source bytes without Unicode normalization
/// (NFC and NFD spellings do not match each other). Case-insensitive matching
/// uses Unicode simple (one-to-one) case folding, so multi-character folds
/// such as `ß` vs `SS` are not treated as equal.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum MatchCase {
    /// Match Unicode case exactly.
    Sensitive,
    /// Use the regex engine's Unicode-aware simple case folding.
    #[default]
    Insensitive,
}

/// Direction used to select one match relative to a byte position.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SearchDirection {
    /// Select the first match starting at or after the position.
    Next,
    /// Select the last match ending at or before the position.
    Previous,
}

/// One selected match and its position among all non-overlapping matches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SearchNavigation {
    range: TextRange,
    ordinal: usize,
    match_count: usize,
    wrapped: bool,
}

impl SearchNavigation {
    /// Returns the selected UTF-8 source range.
    pub const fn range(self) -> TextRange {
        self.range
    }

    /// Returns the one-based index of the selected match.
    pub const fn ordinal(self) -> usize {
        self.ordinal
    }

    /// Returns the total number of non-overlapping matches.
    pub const fn match_count(self) -> usize {
        self.match_count
    }

    /// Returns whether navigation crossed a document boundary.
    pub const fn wrapped(self) -> bool {
        self.wrapped
    }
}

// Group by match start, never by a slice cut through a potential match.
// At the desktop's 8 MiB limit this retains at most 2,048 blocks.
const INDEX_BLOCK_BYTES: usize = 4096;

struct MatchBlock {
    first: TextRange,
    last: TextRange,
    before: usize,
}

/// A sparse index for repeated navigation in one immutable source revision.
///
/// Discard when the document, revision or query changes. A block records
/// only its outermost matches and the number of matches preceding it.
pub struct LiteralSearchIndex {
    search: LiteralSearch,
    blocks: Vec<MatchBlock>,
    count: usize,
}

impl LiteralSearchIndex {
    /// Returns the exact number of non-overlapping matches in the indexed source.
    pub const fn match_count(&self) -> usize {
        self.count
    }

    /// Like [`LiteralSearch::navigate`], replaying at most one block of matches.
    /// Pass the same unchanged source that was used to build the index.
    pub fn navigate(
        &self,
        source: &str,
        position: usize,
        direction: SearchDirection,
    ) -> Option<SearchNavigation> {
        let candidate = match direction {
            SearchDirection::Next => {
                let index = self
                    .blocks
                    .partition_point(|block| block.last.start() < position);
                self.blocks.get(index)
            }
            SearchDirection::Previous => {
                let end = self
                    .blocks
                    .partition_point(|block| block.first.end() <= position);
                self.blocks[..end].last()
            }
        };
        let Some(block) = candidate else {
            let (range, ordinal) = match direction {
                SearchDirection::Next => (self.blocks.first()?.first, 1),
                SearchDirection::Previous => (self.blocks.last()?.last, self.count),
            };
            return Some(SearchNavigation {
                range,
                ordinal,
                match_count: self.count,
                wrapped: true,
            });
        };
        // Restart only at a match selected by the full scan. Starting at
        // the caret or a fixed byte boundary can change the phase of "aa"
        // in "aaaaa", even when every candidate is a valid UTF-8 range.
        let start = block.first.start();
        let segment = source.get(start..block.last.end())?;
        let local = self
            .search
            .navigate(segment, position.saturating_sub(start), direction)?;
        Some(SearchNavigation {
            range: TextRange::new(start + local.range.start(), start + local.range.end()),
            ordinal: block.before + local.ordinal,
            match_count: self.count,
            wrapped: false,
        })
    }
}

/// A complete replacement for one validated source scope.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiteralReplacement {
    text: String,
    replacement_count: usize,
}

impl LiteralReplacement {
    /// Returns the replacement text for the requested scope.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Consumes the result and returns its replacement text.
    pub fn into_text(self) -> String {
        self.text
    }

    /// Returns the number of replaced non-overlapping matches.
    pub const fn replacement_count(&self) -> usize {
        self.replacement_count
    }
}

/// A validated replacement scope together with minimal [`TextEdit`] deltas for
/// constructing a compact [`super::edit::EditTransaction`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiteralReplacementPlan {
    scoped_text: String,
    edits: Vec<TextEdit>,
    replacement_count: usize,
}

impl LiteralReplacementPlan {
    /// Returns the full replacement text for the validated scope.
    pub fn scoped_text(&self) -> &str {
        &self.scoped_text
    }

    /// Returns the ordered non-overlapping edits in full-document byte offsets.
    ///
    /// Empty when every match inside the scope already equals the replacement.
    pub fn edits(&self) -> &[TextEdit] {
        &self.edits
    }

    /// Consumes the plan and returns its ordered edits.
    pub fn into_edits(self) -> Vec<TextEdit> {
        self.edits
    }

    /// Returns the total number of non-overlapping matches found in scope.
    pub const fn replacement_count(&self) -> usize {
        self.replacement_count
    }
}

/// A compiled, literal-only search query.
///
/// Metacharacters are escaped before compilation. The engine guarantees linear
/// matching time, reports source byte ranges directly, and avoids retaining a
/// potentially document-sized match vector.
#[derive(Clone)]
pub struct LiteralSearch {
    matcher: Option<Regex>,
    max_match_bytes: usize,
}

impl LiteralSearch {
    /// Compiles a bounded literal query with the requested case policy.
    ///
    /// An empty query is valid and intentionally matches nothing.
    ///
    /// # Errors
    ///
    /// Returns [`SearchError::QueryTooLong`] when the query exceeds the public
    /// ceiling, or [`SearchError::PatternRejected`] when the escaped literal
    /// cannot compile inside the internal memory limits.
    pub fn new(query: &str, match_case: MatchCase) -> Result<Self, SearchError> {
        if query.len() > MAX_LITERAL_QUERY_BYTES {
            return Err(SearchError::QueryTooLong {
                actual: query.len(),
                maximum: MAX_LITERAL_QUERY_BYTES,
            });
        }
        if query.is_empty() {
            return Ok(Self {
                matcher: None,
                max_match_bytes: 0,
            });
        }

        let matcher = RegexBuilder::new(&regex::escape(query))
            .case_insensitive(match_case == MatchCase::Insensitive)
            .unicode(true)
            .size_limit(MAX_COMPILED_PATTERN_BYTES)
            .dfa_size_limit(MAX_DFA_CACHE_BYTES)
            .build()
            .map_err(|_| SearchError::PatternRejected)?;
        Ok(Self {
            matcher: Some(matcher),
            // Simple folding preserves the scalar count, but each scalar
            // in the source can occupy up to four bytes.
            max_match_bytes: match match_case {
                MatchCase::Sensitive => query.len(),
                MatchCase::Insensitive => 4 * query.chars().count(),
            },
        })
    }

    /// Counts matches and saves sparse checkpoints for repeated navigation.
    pub fn index(&self, source: &str) -> LiteralSearchIndex {
        let mut blocks: Vec<MatchBlock> = Vec::new();
        let mut count = 0;
        for range in self.ranges(source) {
            if let Some(block) = blocks.last_mut()
                && block.first.start() / INDEX_BLOCK_BYTES == range.start() / INDEX_BLOCK_BYTES
            {
                block.last = range;
            } else {
                blocks.push(MatchBlock {
                    first: range,
                    last: range,
                    before: count,
                });
            }
            count += 1;
        }
        LiteralSearchIndex {
            search: self.clone(),
            blocks,
            count,
        }
    }

    /// Counts non-overlapping matches without retaining their ranges.
    pub fn match_count(&self, source: &str) -> usize {
        self.matcher.as_ref().map_or(0, |matcher| {
            matcher
                .find_iter(source)
                .fold(0_usize, |count, _| count.saturating_add(1))
        })
    }

    /// Returns every non-overlapping match in `source`, in order.
    ///
    /// Ranges come from the engine, so they are exact source byte ranges even
    /// when case folding changes a character's encoded length.
    pub fn ranges<'a>(&'a self, source: &'a str) -> impl Iterator<Item = TextRange> + 'a {
        self.matcher
            .iter()
            .flat_map(move |matcher| matcher.find_iter(source))
            .map(|found| TextRange::new(found.start(), found.end()))
    }

    /// Selects one match relative to `position` and reports wrap behavior.
    ///
    /// Positions beyond the source are clamped to its byte length. They do not
    /// need to be UTF-8 boundaries because matching comparisons use byte
    /// offsets and returned ranges always come from the UTF-8-aware engine.
    pub fn navigate(
        &self,
        source: &str,
        position: usize,
        direction: SearchDirection,
    ) -> Option<SearchNavigation> {
        self.navigate_chunks(std::iter::once(source), source.len(), position, direction)
    }

    /// Like [`Self::navigate`], using byte offsets relative to the given slice.
    /// Counts all matches while buffering only a bounded window of rope chunks.
    pub fn navigate_rope(
        &self,
        source: RopeSlice<'_>,
        position: usize,
        direction: SearchDirection,
    ) -> Option<SearchNavigation> {
        self.navigate_chunks(source.chunks(), source.len_bytes(), position, direction)
    }

    // When a window is ready for scanning, return the prefix we can discard
    // afterwards even if we find no match. Always make at least one block
    // of progress except on the final flush.
    const fn scan_prefix(&self, window: &str, complete: bool) -> Option<usize> {
        if complete {
            return Some(window.len());
        }
        if window.len() < SEARCH_BLOCK_BYTES + self.max_match_bytes {
            return None;
        }
        // Only the last max_match_bytes - 1 bytes can start a partial match.
        Some(window.ceil_char_boundary(window.len() - self.max_match_bytes + 1))
    }

    fn navigate_chunks<'a>(
        &self,
        chunks: impl Iterator<Item = &'a str>,
        length: usize,
        position: usize,
        direction: SearchDirection,
    ) -> Option<SearchNavigation> {
        let matcher = self.matcher.as_ref()?;
        let position = position.min(length);
        let mut first = None;
        let mut last = None;
        let mut selected = None;
        let mut match_count = 0_usize;

        let mut record = |found: TextRange| {
            match_count = match_count.saturating_add(1);
            let candidate = (found, match_count);
            first.get_or_insert(candidate);
            last = Some(candidate);
            match direction {
                SearchDirection::Next if selected.is_none() && found.start() >= position => {
                    selected = Some(candidate);
                }
                SearchDirection::Previous if found.end() <= position => {
                    selected = Some(candidate);
                }
                SearchDirection::Next | SearchDirection::Previous => {}
            }
        };

        let mut window = String::new();
        let mut base = 0;
        for chunk in chunks {
            if chunk.len() == length {
                self.ranges(chunk).for_each(&mut record);
                break;
            }
            window.push_str(chunk);
            let complete = base + window.len() == length;
            let Some(mut resume) = self.scan_prefix(&window, complete) else {
                continue;
            };
            // Simple folding preserves scalar count, so a complete match
            // cannot hide an earlier start that still needs more input.
            for found in matcher.find_iter(&window) {
                record(TextRange::new(base + found.start(), base + found.end()));
                // A committed match can extend into the retained suffix.
                // Never restart inside it, even for self-overlapping literals.
                resume = resume.max(found.end());
            }
            window.drain(..resume);
            base += resume;
        }

        let (range, ordinal, wrapped) = match (direction, selected) {
            (_, Some((range, ordinal))) => (range, ordinal, false),
            (SearchDirection::Next, None) => {
                let (range, ordinal) = first?;
                (range, ordinal, true)
            }
            (SearchDirection::Previous, None) => {
                let (range, ordinal) = last?;
                (range, ordinal, true)
            }
        };
        Some(SearchNavigation {
            range,
            ordinal,
            match_count,
            wrapped,
        })
    }

    /// Returns whether `range` is exactly one complete match.
    pub fn matches_range(&self, source: &str, range: TextRange) -> bool {
        let Some(matcher) = self.matcher.as_ref() else {
            return false;
        };
        let Some(candidate) = source.get(range.start()..range.end()) else {
            return false;
        };
        if candidate.len() > self.max_match_bytes {
            return false;
        }
        matcher
            .find(candidate)
            .is_some_and(|found| found.start() == 0 && found.end() == candidate.len())
    }

    /// Replaces every non-overlapping match inside one validated source scope.
    ///
    /// The replacement is always literal, including `$` characters. Source
    /// outside the scope is not copied or returned. `None` means no match was
    /// found and lets callers avoid an unnecessary document mutation.
    ///
    /// # Errors
    ///
    /// Returns [`SearchError::InvalidScope`] when the scope is unordered, out
    /// of bounds, or splits a UTF-8 scalar value. It returns a resource error
    /// before allocation when the resulting document would exceed the shared
    /// document ceiling or when bounded allocation is unavailable.
    pub fn replace_all(
        &self,
        source: &str,
        scope: TextRange,
        replacement: &str,
        maximum_result_bytes: usize,
    ) -> Result<Option<LiteralReplacement>, SearchError> {
        let Some(plan) = self.replace_all_plan(source, scope, replacement, maximum_result_bytes)?
        else {
            return Ok(None);
        };
        Ok(Some(LiteralReplacement {
            text: plan.scoped_text,
            replacement_count: plan.replacement_count,
        }))
    }

    /// Plans per-match [`TextEdit`]s and scoped replacement text inside one
    /// validated source scope.
    ///
    /// Up to [`MAX_PER_MATCH_REPLACE_EDITS`] changed matches are emitted as
    /// individual edits so undo retains only the matched and replacement bytes
    /// rather than the entire span between the first and last match. Beyond
    /// that ceiling the edits collapse into one minimal bounding-span edit.
    ///
    /// # Errors
    ///
    /// Returns the same validation and resource errors as [`Self::replace_all`].
    pub fn replace_all_plan(
        &self,
        source: &str,
        scope: TextRange,
        replacement: &str,
        maximum_result_bytes: usize,
    ) -> Result<Option<LiteralReplacementPlan>, SearchError> {
        self.replace_all_plan_with_limit(
            source,
            scope,
            replacement,
            maximum_result_bytes,
            MAX_PER_MATCH_REPLACE_EDITS,
        )
    }

    fn measure_replace_all<'a>(
        matcher: &Regex,
        source: &'a str,
        scope: TextRange,
        replacement: &str,
        maximum_result_bytes: usize,
    ) -> Result<Option<(&'a str, usize, usize)>, SearchError> {
        let Some(segment) = source.get(scope.start()..scope.end()) else {
            return Err(SearchError::InvalidScope {
                start: scope.start(),
                end: scope.end(),
                source_len: source.len(),
            });
        };
        let mut replacement_count = 0_usize;
        let mut removed_bytes = 0_usize;
        for found in matcher.find_iter(segment) {
            removed_bytes = removed_bytes
                .checked_add(found.end().saturating_sub(found.start()))
                .ok_or(SearchError::ResultTooLarge {
                    projected: usize::MAX,
                    maximum: maximum_result_bytes,
                })?;
            replacement_count = replacement_count.saturating_add(1);
        }
        if replacement_count == 0 {
            return Ok(None);
        }
        let inserted_bytes = replacement.len().checked_mul(replacement_count).ok_or(
            SearchError::ResultTooLarge {
                projected: usize::MAX,
                maximum: maximum_result_bytes,
            },
        )?;
        let scoped_result_bytes = segment
            .len()
            .checked_sub(removed_bytes)
            .and_then(|retained| retained.checked_add(inserted_bytes))
            .ok_or(SearchError::ResultTooLarge {
                projected: usize::MAX,
                maximum: maximum_result_bytes,
            })?;
        let projected = source
            .len()
            .checked_sub(segment.len())
            .and_then(|outside| outside.checked_add(scoped_result_bytes))
            .ok_or(SearchError::ResultTooLarge {
                projected: usize::MAX,
                maximum: maximum_result_bytes,
            })?;
        if projected > maximum_result_bytes {
            return Err(SearchError::ResultTooLarge {
                projected,
                maximum: maximum_result_bytes,
            });
        }
        Ok(Some((segment, replacement_count, scoped_result_bytes)))
    }

    fn replace_all_plan_with_limit(
        &self,
        source: &str,
        scope: TextRange,
        replacement: &str,
        maximum_result_bytes: usize,
        per_match_limit: usize,
    ) -> Result<Option<LiteralReplacementPlan>, SearchError> {
        if replacement.len() > MAX_LITERAL_REPLACEMENT_BYTES {
            return Err(SearchError::ReplacementTooLong {
                actual: replacement.len(),
                maximum: MAX_LITERAL_REPLACEMENT_BYTES,
            });
        }
        let Some(matcher) = self.matcher.as_ref() else {
            if source.get(scope.start()..scope.end()).is_none() {
                return Err(SearchError::InvalidScope {
                    start: scope.start(),
                    end: scope.end(),
                    source_len: source.len(),
                });
            }
            return Ok(None);
        };
        let Some((segment, replacement_count, scoped_result_bytes)) =
            Self::measure_replace_all(matcher, source, scope, replacement, maximum_result_bytes)?
        else {
            return Ok(None);
        };

        let mut scoped_text = String::new();
        scoped_text
            .try_reserve_exact(scoped_result_bytes)
            .map_err(|_| SearchError::AllocationUnavailable {
                requested: scoped_result_bytes,
            })?;
        let mut edits = Vec::new();
        let mut collapsed = false;
        let mut first_changed: Option<(usize, usize)> = None;
        let mut last_changed: Option<(usize, usize)> = None;
        let mut consumed = 0;
        for found in matcher.find_iter(segment) {
            scoped_text.push_str(&segment[consumed..found.start()]);
            let out_start = scoped_text.len();
            scoped_text.push_str(replacement);
            let out_end = scoped_text.len();
            let found_slice = &segment[found.start()..found.end()];
            if found_slice != replacement {
                first_changed.get_or_insert_with(|| (found.start(), out_start));
                last_changed = Some((found.end(), out_end));
                if !collapsed {
                    if edits.len() < per_match_limit {
                        edits.push(TextEdit::replace(
                            TextRange::new(
                                scope.start() + found.start(),
                                scope.start() + found.end(),
                            ),
                            replacement,
                            found_slice,
                        ));
                    } else {
                        edits.clear();
                        collapsed = true;
                    }
                }
            }
            consumed = found.end();
        }
        scoped_text.push_str(&segment[consumed..]);
        debug_assert_eq!(scoped_text.len(), scoped_result_bytes);
        if collapsed
            && let (Some((src_start, out_start)), Some((src_end, out_end))) =
                (first_changed, last_changed)
        {
            edits.push(TextEdit::replace(
                TextRange::new(scope.start() + src_start, scope.start() + src_end),
                &scoped_text[out_start..out_end],
                &segment[src_start..src_end],
            ));
        }
        Ok(Some(LiteralReplacementPlan {
            scoped_text,
            edits,
            replacement_count,
        }))
    }
}

/// A bounded literal-search validation failure.
#[derive(Clone, PartialEq, Eq, Error, Debug)]
pub enum SearchError {
    /// The query exceeds the public resource ceiling.
    #[error("search query is {actual} bytes; the maximum is {maximum} bytes")]
    QueryTooLong {
        /// Actual query length in UTF-8 bytes.
        actual: usize,
        /// Maximum accepted query length in UTF-8 bytes.
        maximum: usize,
    },
    /// The literal replacement exceeds the public resource ceiling.
    #[error("replacement text is {actual} bytes; the maximum is {maximum} bytes")]
    ReplacementTooLong {
        /// Actual replacement length in UTF-8 bytes.
        actual: usize,
        /// Maximum accepted replacement length in UTF-8 bytes.
        maximum: usize,
    },
    /// The escaped query exceeded an internal regex compilation safety limit.
    #[error("search query could not be prepared within the configured resource limits")]
    PatternRejected,
    /// The replacement scope was unordered, out of bounds, or not UTF-8 aligned.
    #[error("replacement scope {start}..{end} is invalid for {source_len} source bytes")]
    InvalidScope {
        /// Requested inclusive start byte offset.
        start: usize,
        /// Requested exclusive end byte offset.
        end: usize,
        /// Available UTF-8 source bytes.
        source_len: usize,
    },
    /// The operation would create a document beyond the shared byte ceiling.
    #[error("replacement would create {projected} bytes; the maximum is {maximum} bytes")]
    ResultTooLarge {
        /// Projected result length, or `usize::MAX` after arithmetic overflow.
        projected: usize,
        /// Maximum supported document length.
        maximum: usize,
    },
    /// The bounded result allocation could not be reserved.
    #[error("replacement could not reserve {requested} bytes of result memory")]
    AllocationUnavailable {
        /// Exact scoped result allocation requested.
        requested: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::limits::MAX_DOCUMENT_BYTES;

    #[test]
    fn empty_query_matches_nothing_and_performs_no_replacement() {
        let search = LiteralSearch::new("", MatchCase::Insensitive)
            .expect("empty query should be a valid disabled search");

        assert_eq!(search.match_count("anything"), 0);
        assert!(!search.matches_range("anything", TextRange::new(0, 0)));
        assert_eq!(search.navigate("anything", 0, SearchDirection::Next), None);
        assert_eq!(
            search
                .replace_all(
                    "anything",
                    TextRange::new(0, 8),
                    "replacement",
                    MAX_DOCUMENT_BYTES,
                )
                .expect("valid scope should be accepted"),
            None
        );
    }

    #[test]
    fn ranges_are_exact_source_ranges_when_folding_changes_length() {
        // KELVIN SIGN is three bytes and folds to the one-byte letter k.
        let source = "\u{212A}elvin and kelvin";
        let search = LiteralSearch::new("kelvin", MatchCase::Insensitive)
            .expect("ASCII query should compile");

        let ranges: Vec<_> = search.ranges(source).collect();

        assert_eq!(ranges, vec![TextRange::new(0, 8), TextRange::new(13, 19)]);
        assert_eq!(&source[0..8], "\u{212A}elvin");
        assert_eq!(
            LiteralSearch::new("", MatchCase::Insensitive)
                .expect("empty query is valid")
                .ranges(source)
                .count(),
            0
        );
    }

    #[test]
    fn query_is_literal_and_case_policy_is_unicode_aware() {
        let literal = LiteralSearch::new("a.b [x]", MatchCase::Sensitive)
            .expect("literal metacharacters should compile");
        assert_eq!(literal.match_count("a0b x a.b [x]"), 1);

        let sensitive = LiteralSearch::new("école", MatchCase::Sensitive)
            .expect("Unicode query should compile");
        let insensitive = LiteralSearch::new("école", MatchCase::Insensitive)
            .expect("Unicode folded query should compile");
        assert_eq!(sensitive.match_count("ÉCOLE école"), 1);
        assert_eq!(insensitive.match_count("ÉCOLE école"), 2);
    }

    #[test]
    fn next_and_previous_report_ordinals_and_wrap_without_storing_an_index() {
        let search =
            LiteralSearch::new("two", MatchCase::Sensitive).expect("fixture query should compile");
        let source = "two one two three two";

        let second = search
            .navigate(source, 1, SearchDirection::Next)
            .expect("the second match should be selected");
        assert_eq!(second.ordinal(), 2);
        assert_eq!(second.match_count(), 3);

        assert_eq!(
            Some(second),
            Some(SearchNavigation {
                range: TextRange::new(8, 11),
                ordinal: 2,
                match_count: 3,
                wrapped: false,
            })
        );
        assert_eq!(
            search.navigate(source, source.len(), SearchDirection::Next),
            Some(SearchNavigation {
                range: TextRange::new(0, 3),
                ordinal: 1,
                match_count: 3,
                wrapped: true,
            })
        );
        assert_eq!(
            search.navigate(source, 8, SearchDirection::Previous),
            Some(SearchNavigation {
                range: TextRange::new(0, 3),
                ordinal: 1,
                match_count: 3,
                wrapped: false,
            })
        );
        assert_eq!(
            search.navigate(source, 0, SearchDirection::Previous),
            Some(SearchNavigation {
                range: TextRange::new(18, 21),
                ordinal: 3,
                match_count: 3,
                wrapped: true,
            })
        );
    }

    #[test]
    fn index_preserves_nonoverlap_and_skips_empty_blocks() {
        // Odd prefix makes "aa" straddle the first block boundary.
        let source = format!("!{}{}aa", "a".repeat(4100), " ".repeat(9000));
        let search = LiteralSearch::new("aa", MatchCase::Sensitive).unwrap();
        let index = search.index(&source);
        assert_eq!(index.match_count(), 2051);
        assert_eq!(index.blocks.len(), 3);
        assert_eq!(index.blocks[0].last, TextRange::new(4095, 4097));
        assert_eq!(index.blocks[1].first, TextRange::new(4097, 4099));
        for position in [
            0,
            1,
            2,
            3,
            4095,
            4096,
            4097,
            4098,
            4099,
            4100,
            4101,
            9000,
            source.len(),
            usize::MAX,
        ] {
            for direction in [SearchDirection::Next, SearchDirection::Previous] {
                assert_eq!(
                    index.navigate(&source, position, direction),
                    search.navigate(&source, position, direction),
                    "{position} {direction:?}"
                );
            }
        }
    }

    #[test]
    fn index_replays_exact_folded_ranges_with_mixed_endings_and_long_literals() {
        let long = format!("!{}", "x".repeat(5000));
        let source = format!("k\r\n{long}\u{212A}\rk\n{long}K");
        for query in ["", "missing", "k", "k\r", &long] {
            for case in [MatchCase::Sensitive, MatchCase::Insensitive] {
                let search = LiteralSearch::new(query, case).unwrap();
                let index = search.index(&source);
                assert_eq!(index.match_count(), search.match_count(&source));
                for position in [0, 1, 5002, 5003, 5004, 5006, 5007, source.len(), usize::MAX] {
                    for direction in [SearchDirection::Next, SearchDirection::Previous] {
                        assert_eq!(
                            index.navigate(&source, position, direction),
                            search.navigate(&source, position, direction),
                            "{case:?} {position} {direction:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rope_search_flushes_a_full_block_and_keeps_only_possible_starts() {
        let folded = LiteralSearch::new("kk", MatchCase::Insensitive).unwrap();
        // Two folded scalars may occupy eight source bytes. Retain seven
        // bytes at most and never retain a partial UTF-8 scalar.
        let block = "a".repeat(32 * 1024);
        let window = format!("{block}12345678");
        assert_eq!(folded.scan_prefix(&window[..window.len() - 1], false), None);
        assert_eq!(folded.scan_prefix(&window, false), Some(block.len() + 1));
        assert_eq!(
            folded.scan_prefix(&format!("{block}\u{10400}\u{10400}"), false),
            Some(block.len() + 4)
        );
        assert_eq!(folded.scan_prefix("end", true), Some(3));
    }

    #[test]
    fn streaming_matches_flat_navigation_at_every_split_of_a_folded_literal() {
        // End the first window exactly at the scan threshold, independent
        // of Ropey's current choice of leaf size.
        let search = LiteralSearch::new("kkk", MatchCase::Insensitive).unwrap();
        let run = "\u{212A}kK\u{212A}\u{212A}\u{212A}k\u{212A}K\u{212A}k";
        let boundary = SEARCH_BLOCK_BYTES + search.max_match_bytes;
        for (split, _) in run.char_indices() {
            let start = boundary - split;
            let source = format!("{}{run}x", " ".repeat(start));
            let chunks = [&source[..boundary], &source[boundary..]];
            for position in start..=start + run.len() {
                for direction in [SearchDirection::Next, SearchDirection::Previous] {
                    assert_eq!(
                        search.navigate_chunks(
                            chunks.into_iter(),
                            source.len(),
                            position,
                            direction
                        ),
                        search.navigate(&source, position, direction),
                        "split {split}, position {position}, {direction:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn rope_navigation_matches_flat_offsets_for_subslices_and_long_literals() {
        let long = format!("!{}", "界".repeat(MAX_LITERAL_QUERY_BYTES / 3));
        let mixed = "café\r\nCAFE\u{301}\r\u{212A}elvin\nΣςσß.*[]".repeat(3_000);
        let source = format!("{mixed}{long}{long}界\n{mixed}");
        let rope = ropey::Rope::from_str(&format!("前{source}後"));
        let slice = rope.byte_slice("前".len().."前".len() + source.len());
        for query in [
            "",
            "é\r\nca",
            "e\u{301}\rK",
            "\u{212A}elvin",
            "σσ",
            "SS",
            ".*[]",
            &long,
        ] {
            for case in [MatchCase::Sensitive, MatchCase::Insensitive] {
                let search = LiteralSearch::new(query, case).unwrap();
                for position in [0, mixed.len() + 1, source.len(), usize::MAX] {
                    for direction in [SearchDirection::Next, SearchDirection::Previous] {
                        assert_eq!(
                            search.navigate_rope(slice, position, direction),
                            search.navigate(&source, position, direction),
                            "{case:?}, {position}, {direction:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn insensitive_find_preserves_normalization_and_uses_simple_folding() {
        let source = "界\tCAFÉ cafe\u{301} Straße STRASSE";
        for (query, expected) in [
            ("café", "CAFÉ"),
            ("cafe\u{301}", "cafe\u{301}"),
            ("strasse", "STRASSE"),
        ] {
            let search = LiteralSearch::new(query, MatchCase::Insensitive).expect("compile");
            assert_eq!(search.match_count(source), 1);
            let start = source.find(expected).expect("fixture");
            assert!(search.matches_range(source, TextRange::new(start, start + expected.len())));
        }
    }

    #[test]
    fn exact_match_accepts_the_widest_source_spelling() {
        let folded = LiteralSearch::new("\u{10400}", MatchCase::Insensitive).unwrap();
        assert!(folded.matches_range("\u{10428}", TextRange::new(0, 4)));
        let sensitive = LiteralSearch::new("aa", MatchCase::Sensitive).unwrap();
        assert!(sensitive.matches_range("aa", TextRange::new(0, 2)));
        assert!(!sensitive.matches_range("aaa", TextRange::new(0, 3)));
    }

    #[test]
    fn exact_match_check_rejects_partial_and_invalid_ranges() {
        let search =
            LiteralSearch::new("é", MatchCase::Insensitive).expect("fixture query should compile");

        assert!(search.matches_range("xÉy", TextRange::new(1, 3)));
        assert!(!search.matches_range("xÉy", TextRange::new(0, 3)));
        assert!(!search.matches_range("xÉy", TextRange::new(2, 3)));
        assert!(!search.matches_range("xÉy", TextRange::new(4, 3)));
    }

    #[test]
    fn replace_all_is_literal_and_confined_to_the_validated_scope() {
        let search = LiteralSearch::new("cat", MatchCase::Insensitive)
            .expect("fixture query should compile");
        let source = "Cat cat CAT outside";
        let replaced = search
            .replace_all(source, TextRange::new(4, 11), "$1", MAX_DOCUMENT_BYTES)
            .expect("valid scope should be accepted")
            .expect("scope should contain matches");

        assert_eq!(replaced.text(), "$1 $1");
        assert_eq!(replaced.replacement_count(), 2);
        assert_eq!(replaced.into_text(), "$1 $1");
        assert_eq!(source, "Cat cat CAT outside");
    }

    #[test]
    fn replacement_rejects_unordered_out_of_bounds_and_split_utf8_scopes() {
        let search =
            LiteralSearch::new("x", MatchCase::Sensitive).expect("fixture query should compile");

        for range in [
            TextRange::new(2, 1),
            TextRange::new(0, 4),
            TextRange::new(1, 2),
        ] {
            assert!(matches!(
                search.replace_all("éx", range, "y", MAX_DOCUMENT_BYTES),
                Err(SearchError::InvalidScope { .. })
            ));
        }
    }

    #[test]
    fn replacement_rejects_document_growth_before_allocating_the_result() {
        let search =
            LiteralSearch::new("x", MatchCase::Sensitive).expect("fixture query should compile");
        let source = "xxx";
        let replacement = "yyyy";

        assert!(matches!(
            search.replace_all(
                source,
                TextRange::new(0, source.len()),
                replacement,
                8,
            ),
            Err(SearchError::ResultTooLarge {
                projected,
                maximum: 8,
            }) if projected == 12
        ));
    }

    #[test]
    fn replacement_accepts_the_exact_document_size_ceiling() {
        let search =
            LiteralSearch::new("x", MatchCase::Sensitive).expect("fixture query should compile");
        let replacement = "yyyy";
        let replaced = search
            .replace_all("xx", TextRange::new(0, 2), replacement, 8)
            .expect("the exact result ceiling should be accepted")
            .expect("both literals should be replaced");

        assert_eq!(replaced.replacement_count(), 2);
        assert_eq!(replaced.text().len(), 8);
    }

    #[test]
    fn query_resource_ceiling_is_exact() {
        let accepted = "x".repeat(MAX_LITERAL_QUERY_BYTES);
        let rejected = "x".repeat(MAX_LITERAL_QUERY_BYTES + 1);

        assert!(LiteralSearch::new(&accepted, MatchCase::Sensitive).is_ok());
        assert!(matches!(
            LiteralSearch::new(&rejected, MatchCase::Sensitive),
            Err(SearchError::QueryTooLong {
                actual,
                maximum: MAX_LITERAL_QUERY_BYTES,
            }) if actual == MAX_LITERAL_QUERY_BYTES + 1
        ));
    }

    #[test]
    fn replacement_resource_ceiling_is_exact() {
        let search =
            LiteralSearch::new("x", MatchCase::Sensitive).expect("fixture query should compile");
        let accepted = "y".repeat(MAX_LITERAL_REPLACEMENT_BYTES);
        let rejected = "y".repeat(MAX_LITERAL_REPLACEMENT_BYTES + 1);

        assert!(
            search
                .replace_all("x", TextRange::new(0, 1), &accepted, MAX_DOCUMENT_BYTES,)
                .is_ok()
        );
        assert!(matches!(
            search.replace_all(
                "x",
                TextRange::new(0, 1),
                &rejected,
                MAX_DOCUMENT_BYTES,
            ),
            Err(SearchError::ReplacementTooLong {
                actual,
                maximum: MAX_LITERAL_REPLACEMENT_BYTES,
            }) if actual == MAX_LITERAL_REPLACEMENT_BYTES + 1
        ));
    }

    #[test]
    fn replace_all_plan_emits_compact_per_match_edits_for_sparse_matches() {
        use crate::core::document::Document;
        use crate::core::edit::{EditOrigin, EditTimestamp, EditTransaction, Selection};

        let middle = ".".repeat(100_000);
        let source = format!("prefix alpha{middle}ALPHA suffix");
        let scope = TextRange::new(7, source.len() - 7);
        let search = LiteralSearch::new("alpha", MatchCase::Insensitive).expect("compile");
        let plan = search
            .replace_all_plan(&source, scope, "omega", MAX_DOCUMENT_BYTES)
            .expect("valid plan")
            .expect("two matches");

        assert_eq!(plan.replacement_count(), 2);
        assert_eq!(plan.edits().len(), 2);
        assert_eq!(plan.edits()[0].range(), TextRange::new(7, 12));
        assert_eq!(plan.edits()[0].removed(), "alpha");
        assert_eq!(plan.edits()[0].inserted(), "omega");
        assert_eq!(
            plan.edits()[1].range(),
            TextRange::new(12 + middle.len(), 17 + middle.len())
        );
        assert_eq!(plan.edits()[1].removed(), "ALPHA");
        assert_eq!(plan.edits()[1].inserted(), "omega");

        let mut doc = Document::from_bytes(source.as_bytes()).expect("load");
        let tx = EditTransaction::new(
            doc.revision(),
            plan.into_edits(),
            Selection::caret(0),
            Selection::caret(0),
            EditOrigin::Replace,
            EditTimestamp::default(),
        );
        // Retaining only the two 5-byte matches + 5-byte replacements uses 20 bytes
        // instead of ~200 KiB for the bounding span.
        assert_eq!(tx.retained_bytes(), 20);
        let applied = doc.apply_transaction(&tx).expect("apply per-match edits");
        assert_eq!(
            doc.rope().to_string(),
            format!("prefix omega{middle}omega suffix")
        );
        doc.apply_transaction(applied.inverse())
            .expect("undo per-match edits");
        assert_eq!(doc.rope().to_string(), source);
    }

    #[test]
    fn replace_all_plan_skips_unchanged_matches_and_collapses_beyond_limit() {
        let search = LiteralSearch::new("aa", MatchCase::Insensitive).expect("compile");
        let unchanged = search
            .replace_all_plan("aa bb aa", TextRange::new(0, 8), "aa", MAX_DOCUMENT_BYTES)
            .expect("valid")
            .expect("matches exist");
        assert_eq!(unchanged.replacement_count(), 2);
        assert_eq!(unchanged.edits(), []);

        // Exact limit stays per-match; one above limit collapses to one bounding span.
        // Leading unchanged bytes inside `scope` ensure `src_start > 0`.
        let source = "prefix ..AA--aa--AA--AA.. suffix";
        let scope = TextRange::new(7, source.len() - 7);
        let at_limit = search
            .replace_all_plan_with_limit(source, scope, "aa", MAX_DOCUMENT_BYTES, 3)
            .expect("valid")
            .expect("matches");
        assert_eq!(at_limit.replacement_count(), 4);
        assert_eq!(at_limit.edits().len(), 3);
        assert_eq!(at_limit.scoped_text(), "..aa--aa--aa--aa..");

        let above_limit = search
            .replace_all_plan_with_limit(source, scope, "aa", MAX_DOCUMENT_BYTES, 2)
            .expect("valid")
            .expect("matches");
        assert_eq!(above_limit.replacement_count(), 4);
        assert_eq!(above_limit.edits().len(), 1);
        assert_eq!(above_limit.edits()[0].range(), TextRange::new(9, 23));
        assert_eq!(above_limit.edits()[0].removed(), "AA--aa--AA--AA");
        assert_eq!(above_limit.edits()[0].inserted(), "aa--aa--aa--aa");
    }
}
