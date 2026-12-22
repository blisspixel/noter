# Beta.2.5 publication verification

GitHub published [v0.1.0-beta.2.5](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.5)
as a prerelease on 2026-12-22 at 07:39 UTC. The tag resolves to
`6de6c0542ccb8a990e5c774851b92d1a47ad0056`, the merge of
[PR #148](https://github.com/blisspixel/noter/pull/148).

| Run on the tagged commit | Result |
| --- | --- |
| [Main CI](https://github.com/blisspixel/noter/actions/runs/50989301488) | Passed (all 35 jobs) |
| [Release dry run](https://github.com/blisspixel/noter/actions/runs/50989436468) | Four target builds and global assembly passed. Host skipped. |
| [Publication](https://github.com/blisspixel/noter/actions/runs/51000524293) | Four target builds, global assembly, and host passed. |

## Public download checks on 2026-12-22

Downloaded all 21 assets with `gh release download v0.1.0-beta.2.5`.
Each byte size and SHA-256 matched the release API. The manifest listed
the other 20 downloads, and its SHA-256 was
`7def15ee5a0ec40ae647314dcef32b8afb1c72a82ef1ad08d382434198128e8d`.
Every file passed the following provenance check with its own path as FILE.

```sh
gh attestation verify FILE --repo blisspixel/noter \
  --source-digest 6de6c0542ccb8a990e5c774851b92d1a47ad0056 \
  --signer-workflow blisspixel/noter/.github/workflows/release.yml
```

All six checksums in `sha256.sum` matched both the downloaded bytes and
the individual `.sha256` sidecars. All four platform archives contained
`THIRD-PARTY-LICENSES.html` and `Inter-OFL.txt`. Each target SBOM parsed as
CycloneDX 1.5 XML (`{http://cyclonedx.org/schema/bom/1.5}bom`) with component
entries.

| Windows check | Observed result |
| --- | --- |
| x64 ZIP SHA-256 | `2ebe9c93797b755b6500b41badfc2e6ada42090d24b482fa5795849cea2d76c1` |
| Extracted executable SHA-256 | `44c3e58c21339d597f9e4b80af0835ee7ca889eedb38eed806f1f9aa5ff0581b` |
| Extracted executable with `--version` | `noter 0.1.0-beta.2.5` |

This checks published artifacts and build provenance. Native signing,
clean-machine installation and rollback, the recovery and editor matrices,
and RC dogfood remain separate [release gates](../RELEASING.md).
