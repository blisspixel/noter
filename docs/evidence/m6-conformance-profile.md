# M6 Markdown Conformance Profile and Feature Map

**Prepared:** 2026-12-07

**Updated:** 2026-12-21

**Status:** Core quality engine (`src/core/markdown_quality.rs`), conformance
fixtures (`tests/markdown_conformance.rs`), latency benchmark
(`benches/markdown_quality_latency.rs`), real-quality status-bar counts, and
explicit GUI dialogs (`Edit > Format Markdown...`, `View > Markdown
Diagnostics...`) implemented. Native screen-reader, IME, and continuous-editor
parity remain tracked under `#51`, `#52`, `#53`, and `#54`.

## Ratified syntax profile

Noter uses `pulldown-cmark` as its sole Markdown structure parser. Two explicit
profiles are defined in `noter::core::markdown_quality::MarkdownProfile`:

| Profile | Identifier | Enabled `pulldown-cmark` options |
| --- | --- | --- |
| `CommonMarkOnly` | `commonmark-0.31.2` | `Options::empty()` |
| `PortableGfm` (default) | `commonmark-0.31.2+gfm-subset` | `ENABLE_STRIKETHROUGH`, `ENABLE_TABLES`, `ENABLE_TASKLISTS` |

### Disabled optional extensions

The following `pulldown-cmark` extensions are explicitly disabled in both
ratified profiles so an enabled parser flag is never mistaken for conformance
evidence:

- `ENABLE_FOOTNOTES` / `ENABLE_OLD_FOOTNOTES`
- `ENABLE_DEFINITION_LIST`
- `ENABLE_SMART_PUNCTUATION`
- `ENABLE_MATH`
- `ENABLE_WIKILINKS`
- `ENABLE_HEADING_ATTRIBUTES`
- `ENABLE_YAML_STYLE_METADATA_BLOCKS` / `ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS`
  (top-of-file YAML `---` and TOML `+++` front matter are split and preserved
  byte-for-byte before parsing via `split_front_matter`)

## Feature-to-fixture map

| Specification area | Reference | Conformance test |
| --- | --- | --- |
| Thematic breaks, ATX/Setext headings, code blocks, HTML blocks, link ref defs, block quotes, lists, inlines, breaks, escapes, entities | CommonMark 0.31.2 sections 2.4-2.5, 4.1-4.8, 5.1-5.3, 6.1-6.8 | `tests/markdown_conformance.rs::commonmark_0312_leaf_and_container_blocks_round_trip_with_semantic_equivalence` |
| GFM strikethrough, tables with column alignment, task lists, disabled non-ratified extensions | GFM spec (tables, strikethrough, task list items) | `tests/markdown_conformance.rs::gfm_subset_profile_supports_tables_strikethrough_and_task_lists_only` |
| UTF-8 BOM, YAML/TOML front matter, multibyte CJK, combining marks, bidi controls, C0 controls, mixed CRLF/LF/CR, single-step Undo | FR-103, FR-116 | `tests/markdown_conformance.rs::multibyte_wide_combining_control_and_mixed_eol_documents_preserve_exact_bytes` |
| Offline-only analysis, inert raw HTML, no remote fetch | FR-106 | `tests/markdown_conformance.rs::local_link_and_remote_image_diagnostics_stay_offline_and_inert` |
| Safe unambiguous fixes per rule (`MD018`, `MD037`, `MD009`, `MD012`, `MD047`) | FR-102, FR-104, FR-115 | `tests/markdown_conformance.rs::safe_fixes_apply_cleanly_for_all_fixable_rules` |
| Obsidian-style front matter, `[[wikilink]]`, `![[embed]]`, and `> [!NOTE]` callout preservation across edit, format, save, idempotence, and two-step Undo | FR-101, FR-103, FR-116, NFR-REL-01 | `tests/markdown_conformance.rs::obsidian_note_fixture_preserves_frontmatter_wikilinks_embeds_callouts_across_edits_and_save` |
| Format equivalence gate, deterministic idempotence, and Myers `O((N + M) * D)` SES line diff | FR-102, FR-104 | `src/core/markdown_quality.rs::tests::line_diff_proptests::*` |
| Semantic-tree mismatch fail-closed gate, cancellation, 1 MiB ceiling, 262,144 event budget, 1,024 diagnostic cap | FR-105, FR-116 | `src/core/markdown_quality.rs::tests::*` |

## Local release-profile benchmark measurements (Windows 11, Rust 1.100.1)

Command: `cargo bench --locked --bench markdown_quality_latency`

| Input size | Analyze median | Format + semantic-verify median | Pre-cancelled reject |
| --- | ---: | ---: | ---: |
| 64 KiB dense GFM | 2.26 ms (2261.6 us) | 10.58 ms (10579.7 us) | - |
| 512 KiB dense GFM | 15.50 ms (15502.6 us) | 80.21 ms (80210.4 us) | - |
| 1 MiB dense GFM | - | - | 0.00 us |

