//! UI-independent document and editing logic.

/// Pure external-change classification and conflict decisions.
pub mod conflict;
/// Plain-text document loading, representation, and saving.
pub mod document;
/// Revision-checked, reversible source transactions.
pub mod edit;
/// Stable destination classification, identity, and content observations.
pub mod file_observation;
/// Production filesystem storage primitives.
pub mod fs_storage;
/// Pure destructive-action lifecycle state machine.
pub mod lifecycle;
/// Shared product resource ceilings.
pub mod limits;
/// Exact line-ending classification and insertion policy.
pub mod line_endings;
/// Conservative, source-based Markdown diagnostics.
pub mod markdown;
/// Ratified Markdown quality engine: diagnostics, safe fixes, and Format Document.
pub mod markdown_quality;
/// Allocation-free logical-line and UTF-8 caret navigation.
pub mod navigation;
/// Pure crash-recovery scheduling, integrity, and startup disposition.
pub mod recovery;
/// Durable private storage for restart-spanning recovery records.
pub mod recovery_store;
/// Monotonic document revision values.
pub mod revision;
/// Revision-tagged, fault-injectable save protocol.
pub mod save;
/// Bounded evidence and exact path representation for uncertain saves.
pub mod save_recovery;
/// Bounded literal search and replacement policy.
pub mod search;
/// Terminal-safe display of untrusted text.
pub mod terminal_text;
/// Explicit text encoding and byte-order-mark metadata.
pub mod text_format;
/// Bounded, revision-aware undo and redo history.
pub mod undo;
/// Rope-backed virtualized viewport vertical slice for M5 large-file scaling.
pub mod viewport;
/// Shared Unicode word counting and idle-deferred status tracking.
pub mod word_count;
