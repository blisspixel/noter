# Beta.2.6 publication verification

The evaluation prerelease [v0.1.0-beta.2.6](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.6)
came from [PR #170](https://github.com/blisspixel/noter/pull/170), protected
main commit `1f2eca8b91d7e76b6b0aecdd953b1117d4724be1`.
Windows MSI sequence is `0.0.10`. Keep backups. The Windows and macOS
artifacts have GitHub provenance but lack native platform signing.

## Exact source gates

| Check | Observation |
| --- | --- |
| [PR CI](https://github.com/blisspixel/noter/actions/runs/52068286248) | All 36 jobs passed. Earlier Windows runner error 433 was resolved on the integrated source. |
| [Main CI](https://github.com/blisspixel/noter/actions/runs/52083435579) | All 36 jobs passed including the mutation gate across Linux, Windows and macOS. Linux workspace line coverage was 56,279/60,554 (92.94%). The configured trust-kernel report covered 31,551/34,040 (92.69%). |
| [Dry run](https://github.com/blisspixel/noter/actions/runs/52083464360) | All ten non-publication jobs passed. Fresh runners verified the package version, theme check and installer help on Linux x64, Windows x64 and both macOS architectures. Windows installed, ran and removed the MSI. The host job was skipped. |
| [Publication](https://github.com/blisspixel/noter/actions/runs/52097228434) | Four builds, global assembly and attested publication passed. |

The local Linux ARM64 source install from `238e356` used the same Git tree.
`noter --version` returned `noter 0.1.0-beta.2.6`. The installed program
passed `scripts/check_tui_pty.py` and validated Rain on Paper. There is no
Linux ARM64 binary archive. The [native record](linux-arm64-native-2026-12-26.md)
covers the same tree in a screenshot-enabled build.

## Independent review

Two independent passes inspected `c6141ec` and then reviewed the dry-run
package job and documentation corrections. The matrix target was subsequently
bound to the validated first target, identical to the host in all four jobs.
The release remained on hold until the clean integrated checks above.

| Category | Pass 1 / 5 | Pass 2 / 5 | Evidence in the candidate |
| --- | ---: | ---: | --- |
| Correctness | 4 | 4 | `src/tui/quality.rs:218-290` and `src/core/markdown_quality.rs:1195-1231` guard revision and verified candidate identity. |
| User-data safety | 5 | 5 | Beyond ordinary undo checks, `src/core/markdown_quality.rs:2030-2107` covers near-capacity eviction, mixed endings and directional selection. The PTY check compares saved CRLF bytes after review. |
| Security and privacy | 4 | 4 | `src/tui/mod.rs:3340-3349` tests hostile control text. The dry-run job has read-only permissions and independent artifact inventory checks. |
| Performance | 4 | 5 | [Styled screen and cursor comparisons](terminal-output-2026-12-26.md) across two sizes and color settings complement [sparse and dense format cases](sparse-format-2026-12-26.md), including adverse results. |
| Tests | 4 | 4 | `src/tui/mod.rs:3335-3425` covers unseen, stale, oversized and resized reviews. Native package checks and the full mutation matrix subsequently passed. |
| Maintainability | 4 | 4 | `src/tui/output.rs:47-80` isolates frame invalidation, periodic repaint and write failures. |
| Documentation truth | 4 | 4 | The installation and privacy guides distinguish local status from explicit requests in `src/main.rs:106-126,389-415`. |

Open limits include synchronous Markdown analysis, RTL caret and accessibility
defects, native recovery coverage, clean-machine upgrade and rollback, and RC
dogfooding. See [release readiness](../RELEASE_READINESS.md) for scope.

## Public downloads

GitHub published the prerelease on 2026-12-27 at 11:08 UTC. The public
tag resolved to the protected commit above. All 21 downloaded assets
matched the release API sizes and SHA-256 values. All six unified
checksums and the six sidecars matched. All four CycloneDX SBOMs contained
component entries. Each platform archive contained the executable, README,
changelog, license, Inter notice and third-party notices. The SHA-256 of
`dist-manifest.json` was
`f846f7170adfda51105ffd449117c6a11e4fb3089a5c673135481cb1f7875831`.

Each asset passed the following check with its own path as FILE.

```sh
gh attestation verify FILE --repo blisspixel/noter \
  --source-digest 1f2eca8b91d7e76b6b0aecdd953b1117d4724be1 \
  --signer-workflow blisspixel/noter/.github/workflows/release.yml
```
