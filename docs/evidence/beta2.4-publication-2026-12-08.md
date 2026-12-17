# Beta.2.4 publication verification

GitHub published [v0.1.0-beta.2.4](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.4)
as a prerelease on 2026-12-08 at 19:29 UTC. The tag resolves to
`07d40c88576932c1e43b72fd6bd784cafee7685b`, the merge of
[PR #130](https://github.com/blisspixel/noter/pull/130).

| Run on the tagged commit | Result |
| --- | --- |
| [Main CI](https://github.com/blisspixel/noter/actions/runs/48106799636) | Passed |
| [Release dry run](https://github.com/blisspixel/noter/actions/runs/48107020411) | Four target builds and global assembly passed. Host skipped. |
| [Publication](https://github.com/blisspixel/noter/actions/runs/48131419031) | Four target builds, global assembly and host passed. |

## Public download checks on 2026-12-17

Downloaded all 21 assets with `gh release download v0.1.0-beta.2.4`.
Each size and SHA-256 matched the release API. The manifest listed exactly
the other 20 downloads. Its SHA-256 was
`57d0819d098ea9cbec8edde0da39b39ac481b554b4eb7672b1b995a4a1887c0b`.
Every file passed the following provenance check with its own path as FILE.

```sh
gh attestation verify FILE --repo blisspixel/noter \
  --source-digest 07d40c88576932c1e43b72fd6bd784cafee7685b \
  --signer-workflow blisspixel/noter/.github/workflows/release.yml
```

All six checksums in `sha256.sum` matched both the downloaded bytes and
the individual sidecars. All four platform archives contained the dependency
inventory and Inter license. Each target SBOM parsed as CycloneDX 1.5 XML
with component entries.

| Windows check | Observed result |
| --- | --- |
| x64 ZIP SHA-256 | `4100a5c27618909c27f7bc29329a1487b22f45449c4df660cd1ffcbdb8fb0ad9` |
| Extracted executable SHA-256 | `00f831522d332a8da59c0f92053745813a04e1ac645274bc00ef25553e1fa060` |
| Extracted executable with `--version` | `noter 0.1.0-beta.2.4` |

This checks published artifacts and build provenance. Native signing,
clean-machine installation and rollback, the recovery and editor matrices,
and RC dogfood remain separate [release gates](../RELEASING.md).
