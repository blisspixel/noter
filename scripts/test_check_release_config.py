"""Tests for the dependency-free release-configuration validator."""

from __future__ import annotations

import unittest
from unittest.mock import patch

from check_release_config import (
    REPOSITORY_ROOT,
    read_regular_file,
    validate_ci_mutation_topology,
    validate_license_inventory,
    validate_manifest,
    validate_release_artifact_validator,
    validate_release_guides,
    validate_repository,
    validate_sbom_generator,
    validate_toolchain_pin,
    validate_wix,
    validate_workflow,
)


class ReleaseConfigurationTests(unittest.TestCase):
    def test_rejects_unreviewed_windows_cloud_filter_helper_changes(self) -> None:
        original_read = read_regular_file

        def changed_read(path):
            contents = original_read(path)
            if path.name == "ensure_windows_cloud_filter.ps1":
                return contents + b"\n# unreviewed change\n"
            return contents

        with patch("check_release_config.read_regular_file", side_effect=changed_read):
            errors = validate_repository()
        self.assertIn(
            "Windows Cloud Files CI helper differs from its reviewed source", errors
        )

    @classmethod
    def setUpClass(cls) -> None:
        cls.manifest = read_regular_file(REPOSITORY_ROOT / "Cargo.toml").decode("utf-8")
        cls.workflow = read_regular_file(
            REPOSITORY_ROOT / ".github/workflows/release.yml"
        ).decode("utf-8")
        cls.wix = read_regular_file(REPOSITORY_ROOT / "wix/main.wxs")
        cls.platform_manifest = read_regular_file(
            REPOSITORY_ROOT / "crates/noter-platform/Cargo.toml"
        ).decode("utf-8")
        cls.about_config = read_regular_file(REPOSITORY_ROOT / "about.toml").decode(
            "utf-8"
        )
        cls.license_generator = read_regular_file(
            REPOSITORY_ROOT / "scripts/generate_third_party_licenses.py"
        ).decode("utf-8")
        cls.inventory = read_regular_file(
            REPOSITORY_ROOT / "THIRD-PARTY-LICENSES.html"
        ).decode("utf-8")
        cls.ci_workflow = read_regular_file(
            REPOSITORY_ROOT / ".github/workflows/ci.yml"
        ).decode("utf-8")
        cls.sbom_generator = read_regular_file(
            REPOSITORY_ROOT / "scripts/generate_release_sboms.py"
        ).decode("utf-8")
        cls.release_artifact_validator = read_regular_file(
            REPOSITORY_ROOT / "scripts/check_release_artifacts.py"
        )
        cls.readme = read_regular_file(REPOSITORY_ROOT / "README.md").decode("utf-8")
        cls.installation = read_regular_file(
            REPOSITORY_ROOT / "docs/INSTALLATION.md"
        ).decode("utf-8")

    def test_repository_configuration_is_consistent(self) -> None:
        self.assertEqual(validate_repository(), [])

    def test_toolchain_pins_reject_duplicate_manifest_rust_version(self) -> None:
        errors = validate_toolchain_pin(
            'channel = "1.100.1"\n',
            'rust-version = "1.100.1"\n',
            "\n",
            [
                (
                    ".github/workflows/ci.yml",
                    "rust-toolchain.toml\n          toolchain: ${{ steps.rust-toolchain.outputs.channel }}\n",
                )
            ],
        )
        self.assertEqual(
            errors,
            [
                "Cargo.toml must not duplicate rust-version; keep the pin only in rust-toolchain.toml"
            ],
        )

    def test_toolchain_pin_rejects_a_hardcoded_workflow_and_platform_manifest(
        self,
    ) -> None:
        errors = validate_toolchain_pin(
            'channel = "1.100.1"\n',
            "\n",
            'rust-version = "1.100.1"\n',
            [
                (
                    ".github/workflows/security-audit.yml",
                    "rust-toolchain.toml\n          toolchain: 1.99.1\n",
                )
            ],
        )
        self.assertEqual(
            errors,
            [
                "crates/noter-platform/Cargo.toml must not duplicate rust-version; "
                "keep the pin only in rust-toolchain.toml",
                ".github/workflows/security-audit.yml must read its Rust toolchain "
                "from rust-toolchain.toml",
            ],
        )

    def test_toolchain_pin_rejects_a_workflow_without_a_toolchain_step(self) -> None:
        errors = validate_toolchain_pin(
            'channel = "1.100.1"\n',
            "\n",
            "\n",
            [(".github/workflows/ci.yml", "name: CI\ncancel-in-progress: true\n")],
        )
        self.assertEqual(
            errors,
            [
                ".github/workflows/ci.yml must read its Rust toolchain from rust-toolchain.toml",
                ".github/workflows/ci.yml must read its Rust toolchain channel from rust-toolchain.toml",
                ".github/workflows/ci.yml must not set cancel-in-progress: true",
            ],
        )

    def test_toolchain_file_must_declare_a_channel(self) -> None:
        errors = validate_toolchain_pin(
            "\n",
            "\n",
            "\n",
            [],
        )
        self.assertEqual(errors, ["rust-toolchain.toml has no channel pin"])

    def test_rejects_stale_consumer_guide_version(self) -> None:
        for field, marker in (
            ("readme", "Source version"),
            ("installation", "Guide version"),
        ):
            with self.subTest(field=field):
                documents = {"readme": self.readme, "installation": self.installation}
                documents[field] = documents[field].replace(
                    f"**{marker}:** `0.1.0-beta.2.6`",
                    f"**{marker}:** `0.1.0-beta.1`",
                )
                self.assertTrue(validate_release_guides(self.manifest, **documents))

    def test_rejects_old_release_in_installation_recipe(self) -> None:
        for field in ("readme", "installation"):
            for flag in ("-Version", "--version"):
                with self.subTest(field=field, flag=flag):
                    documents = {
                        "readme": self.readme,
                        "installation": self.installation,
                    }
                    documents[field] = documents[field].replace(
                        f"{flag} 0.1.0-beta.2.6", f"{flag} 0.1.0-beta.1", 1
                    )
                    self.assertTrue(validate_release_guides(self.manifest, **documents))

    def test_rejects_unversioned_consumer_installer_download(self) -> None:
        changed = self.installation.replace(
            "v0.1.0-beta.2.6/scripts/install.ps1", "main/scripts/install.ps1"
        )
        self.assertIn(
            "installation guide must download the version-matched installer",
            validate_release_guides(self.manifest, self.readme, changed),
        )

    def test_rejects_missing_consumer_binary_version_selection(self) -> None:
        for field in ("readme", "installation"):
            for flag in ("-Version", "--version"):
                with self.subTest(field=field, flag=flag):
                    documents = {
                        "readme": self.readme,
                        "installation": self.installation,
                    }
                    documents[field] = documents[field].replace(
                        f" {flag} 0.1.0-beta.2.6", "", 1
                    )
                    self.assertTrue(validate_release_guides(self.manifest, **documents))

    def test_release_guides_reject_invalid_package_metadata(self) -> None:
        for manifest in (
            "[package]",
            "[package]\nversion = 3",
            '[package]\nversion = ""',
            "[package",
        ):
            with self.subTest(manifest=manifest):
                self.assertTrue(
                    validate_release_guides(manifest, self.readme, self.installation)
                )

    def test_release_guides_accept_windows_and_mixed_line_endings(self) -> None:
        readme_lf = self.readme.replace("\r\n", "\n")
        installation_lf = self.installation.replace("\r\n", "\n")
        for readme, installation in (
            (readme_lf.replace("\n", "\r\n"), installation_lf),
            (readme_lf, installation_lf.replace("\n", "\r\n")),
            (
                readme_lf.replace("\n", "\r\n"),
                installation_lf.replace("\n", "\r\n"),
            ),
            (readme_lf.replace("\n", "\r\n", 1), installation_lf),
        ):
            with self.subTest(readme=readme[:40], installation=installation[:40]):
                self.assertEqual(
                    validate_release_guides(self.manifest, readme, installation), []
                )

    def test_rejects_additional_stale_installer_downloads(self) -> None:
        for field in ("readme", "installation"):
            for revision in ("main", "v0.1.0-beta.1"):
                for extension in ("ps1", "sh"):
                    with self.subTest(
                        field=field, revision=revision, extension=extension
                    ):
                        documents = {
                            "readme": self.readme,
                            "installation": self.installation,
                        }
                        documents[field] += (
                            "\nhttps://raw.githubusercontent.com/blisspixel/noter/"
                            f"{revision}/scripts/install.{extension}\n"
                        )
                        self.assertTrue(
                            validate_release_guides(self.manifest, **documents)
                        )

    def test_rejects_unpinned_secondary_binary_recipes(self) -> None:
        for flag in ("-Version", "--version"):
            for replacement in ("", f" {flag} 0.1.0-beta.1"):
                with self.subTest(flag=flag, replacement=replacement):
                    original = f" {flag} 0.1.0-beta.2.6"
                    before, separator, after = self.installation.rpartition(original)
                    self.assertEqual(separator, original)
                    changed = before + replacement + after
                    self.assertTrue(
                        validate_release_guides(self.manifest, self.readme, changed)
                    )

    def test_rejects_stale_recipes_with_windows_line_endings(self) -> None:
        changed = (
            self.installation.replace("--binary --version 0.1.0-beta.2.6", "--binary")
            .replace("\r\n", "\n")
            .replace("\n", "\r\n")
        )
        self.assertTrue(validate_release_guides(self.manifest, self.readme, changed))

    def test_rejects_collapsed_overview_only_license_texts(self) -> None:
        generator = self.license_generator.replace("notice_sources", "legal_sources")
        inventory = self.inventory.replace(
            '<section class="license-text">', "<section>"
        ).replace('<li class="notice-source">', "<li>")
        errors = validate_license_inventory(
            self.manifest,
            self.platform_manifest,
            self.about_config,
            generator,
            inventory,
            self.ci_workflow,
        )
        self.assertIn("missing packaged legal-file aggregation", errors)
        self.assertIn(
            "third-party inventory collapses distinct source license texts", errors
        )
        self.assertIn(
            "third-party inventory omits packaged legal-file mappings", errors
        )

    def test_rejects_license_targets_that_differ_from_release_targets(self) -> None:
        about_config = self.about_config.replace(
            '    "x86_64-unknown-linux-gnu",',
            '    "x86_64-unknown-linux-gnu",\n    "x86_64-unknown-linux-musl",',
            1,
        )
        errors = validate_license_inventory(
            self.manifest,
            self.platform_manifest,
            about_config,
            self.license_generator,
            self.inventory,
            self.ci_workflow,
        )
        self.assertIn("license inventory targets differ from the release set", errors)

    def test_rejects_a_nondeterministic_license_generator(self) -> None:
        changed = self.license_generator.replace(
            "ordered_texts.sort(", "sorted(ordered_texts,"
        )
        errors = validate_license_inventory(
            self.manifest,
            self.platform_manifest,
            self.about_config,
            changed,
            self.inventory,
            self.ci_workflow,
        )
        self.assertIn(
            "missing deterministic legal-text ordering",
            errors,
        )

    def test_rejects_an_unbounded_license_inventory_diagnostic(self) -> None:
        changed = self.ci_workflow.replace("| head -c 65536 || true", "|| true")
        errors = validate_license_inventory(
            self.manifest,
            self.platform_manifest,
            self.about_config,
            self.license_generator,
            self.inventory,
            changed,
        )
        self.assertIn("missing license inventory diagnostic output bound", errors)

    def test_rejects_native_windows_script_test_bypasses(self) -> None:
        step = "\n".join(
            [
                "      - name: Run Windows repository validation tests",
                "        if: runner.os == 'Windows'",
                "        run: python -m unittest discover -s scripts -p 'test_*.py'",
            ]
        )
        mutations = {
            "wrong runner": self.ci_workflow.replace(
                "        if: runner.os == 'Windows'",
                "        if: runner.os == 'Linux'",
                1,
            ),
            "no-op command": self.ci_workflow.replace(
                "        run: python -m unittest discover -s scripts -p 'test_*.py'",
                "        run: echo skipped",
                1,
            ),
            "comment-only marker": self.ci_workflow.replace(
                step,
                "\n".join(f"      # {line.strip()}" for line in step.splitlines()),
                1,
            ),
        }

        for description, changed in mutations.items():
            with self.subTest(description):
                errors = validate_license_inventory(
                    self.manifest,
                    self.platform_manifest,
                    self.about_config,
                    self.license_generator,
                    self.inventory,
                    changed,
                )
                self.assertIn(
                    "CI test job differs from its reviewed cross-platform program",
                    errors,
                )

    def test_rejects_a_global_ci_execution_context_bypass(self) -> None:
        changed = self.ci_workflow.replace(
            "permissions:\n",
            "defaults:\n  run:\n    shell: bash -c 'exit 0' {0}\n\npermissions:\n",
            1,
        )

        errors = validate_license_inventory(
            self.manifest,
            self.platform_manifest,
            self.about_config,
            self.license_generator,
            self.inventory,
            changed,
        )

        self.assertIn("CI workflow differs from its reviewed source", errors)

    def test_rejects_unbounded_macos_mutation_codegen_units(self) -> None:
        changed = self.ci_workflow.replace(
            "CARGO_PROFILE_TEST_CODEGEN_UNITS: '8'",
            "CARGO_PROFILE_TEST_CODEGEN_UNITS: '256'",
            1,
        )
        self.assertNotEqual(changed, self.ci_workflow)

        errors = validate_license_inventory(
            self.manifest,
            self.platform_manifest,
            self.about_config,
            self.license_generator,
            self.inventory,
            changed,
        )

        self.assertIn("missing bounded macOS mutation codegen units", errors)

    def test_mutation_topology_requires_complete_partitions_and_a_strict_gate(
        self,
    ) -> None:
        self.assertEqual(validate_ci_mutation_topology(self.ci_workflow), [])
        mutations = {
            "mixed denominator": (
                self.ci_workflow.replace(
                    "            shard: 23/24", "            shard: 23/23"
                ),
                "CI mutation partitions are incomplete, reordered, or inconsistent",
            ),
            "missing shard application": (
                self.ci_workflow.replace(
                    "          --shard ${{ matrix.shard }}\n",
                    "",
                    1,
                ),
                "CI mutation workers do not apply both declared shard partitions",
            ),
            "worker bypass": (
                self.ci_workflow.replace(
                    "    timeout-minutes: 90\n",
                    "    continue-on-error: true\n    timeout-minutes: 90\n",
                    1,
                ),
                "CI mutation workers must fail closed",
            ),
            "skipped failure gate": (
                self.ci_workflow.replace("    if: ${{ always() }}\n", "", 1),
                "missing always-evaluated mutation gate",
            ),
            "missing artifact failure": (
                self.ci_workflow.replace(
                    "          path: mutants.out\n          if-no-files-found: error\n",
                    "          path: mutants.out\n",
                    1,
                ),
                "missing required mutation artifacts",
            ),
        }
        for description, (changed, expected_error) in mutations.items():
            with self.subTest(description):
                self.assertNotEqual(changed, self.ci_workflow)
                self.assertIn(expected_error, validate_ci_mutation_topology(changed))

    def test_recovery_identity_ci_cannot_be_bypassed(self) -> None:
        for original, replacement in (
            (
                "sudo python3 scripts/check_recovery_identity.py --disposable",
                "true # skipped",
            ),
            (
                '--cargo-artifacts "$RUNNER_TEMP/recovery-identity-build.json"',
                "--cargo-artifacts missing.json",
            ),
            (
                "          name: recovery-identity-linux\n",
                "          name: missing-receipt\n",
            ),
        ):
            with self.subTest(original=original):
                changed = self.ci_workflow.replace(original, replacement, 1)
                self.assertNotEqual(changed, self.ci_workflow)
                errors = validate_license_inventory(
                    self.manifest,
                    self.platform_manifest,
                    self.about_config,
                    self.license_generator,
                    self.inventory,
                    changed,
                )
                self.assertIn("CI workflow differs from its reviewed source", errors)
                self.assertIn(
                    "CI test job differs from its reviewed cross-platform program",
                    errors,
                )

    def test_rejects_a_floating_release_tool(self) -> None:
        changed = self.workflow.replace(
            "releases/download/v0.7.5", "releases/latest/download", 1
        )
        self.assertTrue(
            any(
                "floating release-tool download" in error
                for error in validate_workflow(changed)
            )
        )

    def test_rejects_cargo_self_version_as_auditable_identity(self) -> None:
        changed = self.workflow.replace(
            'test ! -L "$auditable_bin"',
            "cargo auditable --version | grep -F '0.7.5'",
            1,
        )

        errors = validate_workflow(changed)

        self.assertIn(
            "release workflow contains ambiguous Cargo self-version probe", errors
        )
        self.assertIn("missing non-symlink POSIX cargo-auditable binary", errors)

    def test_rejects_unverified_windows_auditable_installer(self) -> None:
        changed = self.workflow.replace(
            "cargo-auditable-x86_64-pc-windows-msvc.zip",
            "cargo-auditable-installer.ps1",
            1,
        )

        errors = validate_workflow(changed)

        self.assertIn(
            "release workflow contains unverified Windows cargo-auditable installer",
            errors,
        )
        self.assertIn("missing pinned Windows cargo-auditable archive", errors)

    def test_rejects_changed_windows_auditable_archive_digest(self) -> None:
        changed = self.workflow.replace(
            "83a7d5955c7ac96ede5d896ac9ede5f7ecce9ece0e95d9e47acd766b09e2ef1b",
            "0" * 64,
            1,
        )

        self.assertIn(
            "missing pinned release-tool digest 83a7d5955c7a",
            validate_workflow(changed),
        )

    def test_rejects_pre_host_write_permission(self) -> None:
        changed = self.workflow.replace('"contents": "read"', '"contents": "write"', 1)
        errors = validate_workflow(changed)
        self.assertTrue(any("pre-host" in error for error in errors))

    def test_rejects_release_concurrency_policy_bypasses(self) -> None:
        mutations = {
            "missing policy": self.workflow.replace(
                "concurrency:\n"
                "  group: release-${{ github.event_name == 'workflow_dispatch' && inputs.tag != 'dry-run' && inputs.tag || github.run_id }}\n"
                "  queue: max\n"
                "  cancel-in-progress: false\n\n",
                "",
                1,
            ),
            "shared dry runs": self.workflow.replace(
                "inputs.tag != 'dry-run' && inputs.tag || github.run_id",
                "inputs.tag || github.run_id",
                1,
            ),
            "single pending run": self.workflow.replace(
                "  queue: max",
                "  queue: single",
                1,
            ),
            "missing pending queue": self.workflow.replace(
                "  queue: max\n",
                "",
                1,
            ),
            "canceled publication": self.workflow.replace(
                "  cancel-in-progress: false",
                "  cancel-in-progress: true",
                1,
            ),
        }

        for description, changed in mutations.items():
            with self.subTest(description):
                self.assertNotEqual(changed, self.workflow)
                self.assertIn(
                    "publishing tags must queue without cancellation while PR plans and dry runs stay isolated",
                    validate_workflow(changed),
                )

    def test_rejects_singular_sbom_output(self) -> None:
        changed = self.workflow.replace(
            "steps.cargo-dist.outputs.paths",
            "steps.cargo-cyclonedx.output.paths",
            1,
        )
        self.assertIn(
            "release workflow contains singular SBOM output reference",
            validate_workflow(changed),
        )

    def test_rejects_an_unpinned_action(self) -> None:
        changed = self.workflow.replace(
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "actions/checkout@main",
            1,
        )
        self.assertTrue(
            any("not commit-pinned" in error for error in validate_workflow(changed))
        )

    def test_rejects_publication_outside_protected_main(self) -> None:
        changed = self.workflow.replace(
            '[ "$GITHUB_REF" != "refs/heads/main" ]',
            '[ "$GITHUB_REF" != "refs/heads/release" ]',
            1,
        )
        self.assertIn(
            "missing protected-main publication gate", validate_workflow(changed)
        )

    def test_rejects_publication_after_main_advances(self) -> None:
        changed = self.workflow.replace(
            '[ "$GITHUB_SHA" != "$(git rev-parse origin/main)" ]',
            '[ "$GITHUB_SHA" != "$(git rev-parse HEAD)" ]',
            1,
        )
        self.assertIn(
            "missing initial exact main-tip publication gate",
            validate_workflow(changed),
        )

    def test_rejects_publication_without_exact_main_ci_success(self) -> None:
        changed = self.workflow.replace(
            '.conclusion == "success"', '.conclusion == "failure"', 1
        )

        errors = validate_workflow(changed)

        self.assertIn("missing successful exact-main CI requirement", errors)
        self.assertIn(
            "exact-main CI success must be enforced before release-tag creation",
            errors,
        )

    def test_rejects_ci_gate_for_a_different_revision(self) -> None:
        changed = self.workflow.replace(
            '-f head_sha="$GITHUB_SHA"', '-f head_sha="$RELEASE_COMMIT"', 1
        )

        errors = validate_workflow(changed)

        self.assertIn("missing immutable CI revision selection", errors)
        self.assertIn(
            "exact-main CI success must be enforced before release-tag creation",
            errors,
        )

    def test_rejects_publication_if_main_advances_after_hosting(self) -> None:
        changed = self.workflow.replace(
            '[ "$RELEASE_COMMIT" != "$(git rev-parse origin/main)" ]',
            '[ "$RELEASE_COMMIT" != "$(git rev-parse HEAD)" ]',
            1,
        )
        errors = validate_workflow(changed)
        self.assertIn("missing final exact main-tip publication gate", errors)
        self.assertIn("final main-tip gate must appear exactly once", errors)

    def test_rejects_a_final_main_tip_guard_preserved_only_in_a_comment(
        self,
    ) -> None:
        guard = "\n".join(
            [
                '          if [ "$RELEASE_COMMIT" != "$(git rev-parse origin/main)" ]; then',
                '            echo "Main advanced before final publication; refusing stale publication." >&2',
                "            exit 2",
                "          fi",
            ]
        )
        comment = (
            '          # Marker only: [ "$RELEASE_COMMIT" != '
            '"$(git rev-parse origin/main)" ]'
        )
        changed = self.workflow.replace(guard, comment, 1)

        self.assertNotEqual(changed, self.workflow)
        self.assertIn(
            "final exact main-tip publication gate must be executable in its host step",
            validate_workflow(changed),
        )

    def test_rejects_an_exact_main_tip_guard_hidden_in_dead_shell_control_flow(
        self,
    ) -> None:
        guard = "\n".join(
            [
                '          if [ "$RELEASE_COMMIT" != "$(git rev-parse origin/main)" ]; then',
                '            echo "Main advanced before final publication; refusing stale publication." >&2',
                "            exit 2",
                "          fi",
            ]
        )
        wrapped_guard = "\n".join(
            [
                "          if false; then",
                *[f"  {line}" for line in guard.splitlines()],
                "          fi",
            ]
        )
        changed = self.workflow.replace(guard, wrapped_guard, 1)

        self.assertNotEqual(changed, self.workflow)
        self.assertIn(
            "release workflow differs from its reviewed source",
            validate_workflow(changed),
        )

    def test_rejects_an_immutable_target_gate_moved_after_hosting(self) -> None:
        marker = "      - name: Validate immutable release target"
        start = self.workflow.index(marker)
        end = self.workflow.index("      - ", start + len(marker))
        gate_step = self.workflow[start:end]
        changed = self.workflow[:start] + self.workflow[end:]
        host_start = changed.index("      - id: host")
        host_end = changed.index("      - ", host_start + 1)
        changed = changed[:host_end] + gate_step + changed[host_end:]

        self.assertIn(
            "validated hosting artifacts and immutable target must precede hosting",
            validate_workflow(changed),
        )

    def test_rejects_attestation_moved_before_the_draft_upload(self) -> None:
        marker = "      - name: Attest"
        start = self.workflow.index(marker)
        end = self.workflow.index("      - ", start + len(marker))
        attest_step = self.workflow[start:end]
        changed = self.workflow[:start] + self.workflow[end:]
        host_start = changed.index("      - id: host")
        changed = changed[:host_start] + attest_step + changed[host_start:]

        self.assertIn(
            "artifact assembly, draft upload, remote verification, attestation, and publication steps must remain ordered",
            validate_workflow(changed),
        )

    def test_rejects_skipped_required_release_builds(self) -> None:
        changed = self.workflow.replace(
            "needs.build-local-artifacts.result == 'success' && needs.build-global-artifacts.result == 'success'",
            "(needs.build-local-artifacts.result == 'skipped' || needs.build-global-artifacts.result == 'success')",
            1,
        )

        self.assertIn(
            "missing required successful local and global release builds",
            validate_workflow(changed),
        )

    def test_rejects_collision_prone_artifact_downloads(self) -> None:
        changed = self.workflow.replace(
            "merge-multiple: false", "merge-multiple: true", 1
        )
        errors = validate_workflow(changed)
        self.assertIn(
            "release workflow contains collision-prone release artifact merge", errors
        )
        self.assertIn(
            "every multi-artifact download must preserve source directories", errors
        )

    def test_rejects_remote_asset_verification_after_attestation(self) -> None:
        remote_marker = "      - name: Verify GitHub Draft Release Assets"
        remote_start = self.workflow.index(remote_marker)
        remote_end = self.workflow.index("      - ", remote_start + len(remote_marker))
        remote_step = self.workflow[remote_start:remote_end]
        changed = self.workflow[:remote_start] + self.workflow[remote_end:]
        attestation_start = changed.index("      - name: Attest")
        attestation_end = changed.index("      - ", attestation_start + 1)
        changed = changed[:attestation_end] + remote_step + changed[attestation_end:]

        errors = validate_workflow(changed)
        self.assertIn(
            "artifact assembly, draft upload, remote verification, attestation, and publication steps must remain ordered",
            errors,
        )
        self.assertIn(
            "publication payload, remote draft, and attestation gates must be adjacent",
            errors,
        )

    def test_rejects_remote_asset_digest_readback_bypass(self) -> None:
        changed = self.workflow.replace(
            '--release-json "$RUNNER_TEMP/release.json" \\',
            '--release-json "$RUNNER_TEMP/local.json" \\',
            1,
        )

        self.assertIn(
            "remote draft assets must be read back and verified before attestation",
            validate_workflow(changed),
        )

    def test_rejects_final_tip_check_moved_away_from_publication(self) -> None:
        marker = "          git fetch --no-tags --depth=1 origin main\n"
        start = self.workflow.rindex(marker)
        check_end = self.workflow.index(
            '          gh release edit "$RELEASE_TAG"', start
        )
        checks = self.workflow[start:check_end]
        changed = self.workflow[:start] + self.workflow[check_end:]
        notes_start = changed.index(
            "          {\n", changed.index("Finalize GitHub Release")
        )
        changed = changed[:notes_start] + checks + changed[notes_start:]

        self.assertIn(
            "final main, tag, and remote-asset checks must immediately precede publication",
            validate_workflow(changed),
        )

    def test_rejects_final_remote_asset_check_moved_away_from_publication(self) -> None:
        marker = "          gh api --method GET --paginate --slurp \\\n"
        start = self.workflow.rindex(marker)
        check_end = self.workflow.index(
            '          gh release edit "$RELEASE_TAG"', start
        )
        checks = self.workflow[start:check_end]
        changed = self.workflow[:start] + self.workflow[check_end:]
        notes_start = changed.index(
            "          {\n", changed.index("Finalize GitHub Release")
        )
        changed = changed[:notes_start] + checks + changed[notes_start:]

        self.assertIn(
            "final main, tag, and remote-asset checks must immediately precede publication",
            validate_workflow(changed),
        )

    def test_rejects_unreviewed_release_artifact_validator_changes(self) -> None:
        changed = self.release_artifact_validator.replace(
            b'asset.get("digest") != digest', b'asset.get("digest") == digest', 1
        )
        errors = validate_release_artifact_validator(changed)
        self.assertIn(
            "release artifact validator differs from its reviewed source", errors
        )
        self.assertIn("missing remote SHA-256 digest verification", errors)

    def test_rejects_release_artifact_version_drift(self) -> None:
        changed = self.manifest.replace(
            'version = "0.1.0-beta.2.6"', 'version = "0.1.0-beta.3"', 1
        )
        self.assertIn(
            "release artifact version differs from Cargo package version",
            validate_release_artifact_validator(
                self.release_artifact_validator, changed
            ),
        )

    def test_rejects_missing_release_package_version(self) -> None:
        self.assertIn(
            "release package version must be valid Cargo metadata",
            validate_release_artifact_validator(
                self.release_artifact_validator, "[package]"
            ),
        )

    def test_rejects_cargo_dist_publication_before_attestation(self) -> None:
        changed = self.workflow.replace(
            "--steps=create --steps=upload --output-format=json",
            "--steps=create --steps=upload --steps=release --output-format=json",
            1,
        )

        errors = validate_workflow(changed)
        self.assertIn(
            "release workflow contains pre-attestation cargo-dist publication", errors
        )
        self.assertIn("missing draft-only host upload stages", errors)

    def test_rejects_duplicate_github_release_creation(self) -> None:
        changed = self.workflow.replace(
            'gh release edit "$RELEASE_TAG"',
            'gh release create "$RELEASE_TAG"',
            1,
        )

        errors = validate_workflow(changed)
        self.assertIn("draft release creation must appear exactly once", errors)
        self.assertIn(
            "final publication must edit and publish the attested draft release", errors
        )

    def test_rejects_a_public_release_before_attestation(self) -> None:
        changed = self.workflow.replace(
            "--verify-tag --prerelease --draft \\",
            "--verify-tag --prerelease \\",
            1,
        )

        self.assertIn(
            "draft creation must upload exact artifacts to one verified prerelease draft",
            validate_workflow(changed),
        )

    def test_rejects_draft_creation_without_exact_artifacts(self) -> None:
        changed = self.workflow.replace(
            "            artifacts/*; then", "            ; then", 1
        )

        self.assertIn(
            "draft creation must upload exact artifacts to one verified prerelease draft",
            validate_workflow(changed),
        )

    def test_rejects_unverified_existing_draft_retry(self) -> None:
        changed = self.workflow.replace(
            '[ "$draft" != "true" ]', '[ "$draft" = "true" ]', 1
        )

        self.assertIn(
            "draft retry must verify and replace only the exact private prerelease payload",
            validate_workflow(changed),
        )

    def test_rejects_tag_creation_not_bound_to_the_dispatch_sha(self) -> None:
        changed = self.workflow.replace(
            '-f ref="refs/tags/$RELEASE_TAG" -f sha="$GITHUB_SHA"',
            '-f ref="refs/tags/$RELEASE_TAG" -f sha="$RELEASE_COMMIT"',
            1,
        )

        errors = validate_workflow(changed)
        self.assertIn("missing release-tag commit binding", errors)
        self.assertIn(
            "exact release tag must be atomically created in the immutable-target step",
            errors,
        )

    def test_rejects_a_draft_that_is_never_published(self) -> None:
        changed = self.workflow.replace("--draft=false", "--draft", 1)

        errors = validate_workflow(changed)
        self.assertIn("missing explicit post-attestation release publication", errors)
        self.assertIn(
            "final publication must edit and publish the attested draft release", errors
        )

    def test_rejects_host_job_execution_context_bypasses(self) -> None:
        step = "      - name: Validate immutable release target\n"
        mutations = {
            "spaced step condition": self.workflow.replace(
                step,
                step + "        if : ${{ false }}\n",
                1,
            ),
            "ignored gate failure": self.workflow.replace(
                step,
                step + "        continue-on-error: true\n",
                1,
            ),
            "shell override": self.workflow.replace(
                step + "        shell: bash\n",
                step + "        shell: bash -c 'exit 0' {0}\n",
                1,
            ),
            "step-local shell initialization": self.workflow.replace(
                step + "        shell: bash\n        env:\n          RELEASE_TAG:",
                step + "        shell: bash\n        env:\n"
                "          BASH_ENV: scripts/release-shell-init.sh\n"
                "          RELEASE_TAG:",
                1,
            ),
            "prior environment poisoning": self.workflow.replace(
                step,
                "      - name: Poison later shells\n"
                "        run: echo BASH_ENV=release-shell-init.sh >> $GITHUB_ENV\n"
                + step,
                1,
            ),
        }

        for description, changed in mutations.items():
            with self.subTest(description):
                self.assertNotEqual(changed, self.workflow)
                self.assertIn(
                    "release workflow differs from its reviewed source",
                    validate_workflow(changed),
                )

    def test_rejects_pre_host_release_controls_preserved_only_as_text(self) -> None:
        plan_guard = "\n".join(
            [
                '            if [ "$GITHUB_REF" != "refs/heads/main" ]; then',
                '              echo "Publishing must be dispatched from the protected main branch." >&2',
                "              exit 2",
                "            fi",
            ]
        )
        installer_digest = (
            "a3435e9944f1a1297add11c6a8ac1f543c14a5ea88879ee05b24ff8218d46d87"
        )
        mutations = {
            "commented plan guard": self.workflow.replace(
                plan_guard,
                '            # Marker only: [ "$GITHUB_REF" != "refs/heads/main" ]',
                1,
            ),
            "spaced unpinned action key": self.workflow.replace(
                "      - uses:", "      - uses :", 1
            ),
            "installer digest moved to comment": self.workflow.replace(
                installer_digest,
                "0" * 64,
                1,
            ).replace(
                "\n  host:\n",
                f"\n  # Marker only: {installer_digest}\n  host:\n",
                1,
            ),
        }

        for description, changed in mutations.items():
            with self.subTest(description):
                self.assertNotEqual(changed, self.workflow)
                self.assertIn(
                    "release workflow differs from its reviewed source",
                    validate_workflow(changed),
                )

    def test_rejects_a_release_tag_not_bound_to_the_built_commit(self) -> None:
        changed = self.workflow.replace(
            'git rev-parse "$RELEASE_TAG^{commit}"', "git rev-parse HEAD"
        )
        self.assertIn(
            "release tag must be verified before and after atomic creation",
            validate_workflow(changed),
        )

    def test_rejects_release_tag_guards_preserved_only_in_comments(self) -> None:
        initial_guard = "\n".join(
            [
                '          if [ "$(git rev-parse "$RELEASE_TAG^{commit}")" != "$GITHUB_SHA" ]; then',
                '            echo "The release tag does not identify the exact release candidate." >&2',
                "            exit 2",
                "          fi",
            ]
        )
        final_guard = "\n".join(
            [
                '          if [ "$(git rev-parse "$RELEASE_TAG^{commit}")" != "$RELEASE_COMMIT" ]; then',
                '            echo "The release tag does not identify the built commit." >&2',
                "            exit 2",
                "          fi",
            ]
        )
        marker = 'git rev-parse "$RELEASE_TAG^{commit}"'
        changed = self.workflow.replace(
            initial_guard,
            f"          # Marker only: {marker}",
            1,
        ).replace(
            final_guard,
            f"          # Marker only: {marker}",
            1,
        )

        self.assertNotEqual(changed, self.workflow)
        self.assertIn(
            "release tag binding checks must be executable in their host steps",
            validate_workflow(changed),
        )

    def test_rejects_target_hints_without_verified_tag_creation(self) -> None:
        changed = self.workflow.replace(
            'gh release edit "$RELEASE_TAG" --verify-tag',
            'gh release edit "$RELEASE_TAG" --target "$RELEASE_COMMIT"',
            1,
        )
        errors = validate_workflow(changed)
        self.assertIn(
            "final publication must edit and publish the attested draft release", errors
        )
        self.assertIn(
            "release workflow contains target-commit hint for a possibly existing tag",
            errors,
        )

    def test_rejects_stable_tag_publication(self) -> None:
        changed = self.workflow.replace(
            "^v[0-9]+\\.[0-9]+\\.[0-9]+-[0-9A-Za-z]+([.-][0-9A-Za-z]+)*$",
            "^v[0-9]+\\.[0-9]+\\.[0-9]+$",
            1,
        )
        self.assertIn(
            "missing prerelease-only tag validation", validate_workflow(changed)
        )

    def test_rejects_an_sbom_matrix_missing_a_release_target(self) -> None:
        changed = self.sbom_generator.replace('    "aarch64-apple-darwin",\n', "", 1)
        self.assertIn(
            "missing SBOM target aarch64-apple-darwin",
            validate_sbom_generator(changed),
        )

    def test_rejects_generated_release_notes(self) -> None:
        changed = self.workflow.replace(
            "gh attestation verify PATH_TO_DOWNLOADED_ASSET",
            "announcement_github_body",
            1,
        )
        errors = validate_workflow(changed)
        self.assertIn(
            "release workflow contains unreviewed generated release notes", errors
        )
        self.assertIn("missing attestation-first release guidance", errors)

    def test_rejects_stale_checkpoint_release_notes(self) -> None:
        for stale in (
            "do not use this alpha",
            "deferred to beta.1",
            "For the strongest alpha path",
        ):
            with self.subTest(stale=stale):
                changed = self.workflow + f"\n# {stale}\n"
                errors = validate_workflow(changed)
                self.assertTrue(
                    any(
                        "stale alpha-only" in error or "expired beta.1" in error
                        for error in errors
                    )
                )

    def test_release_notes_require_candidate_evidence(self) -> None:
        changed = self.workflow.replace(
            "docs/RELEASE_READINESS.md", "docs/ALPHA2_CORRECTNESS_MATRIX.md"
        )
        self.assertIn(
            "missing candidate release-readiness evidence", validate_workflow(changed)
        )

    def test_rejects_a_configurable_system_path_install(self) -> None:
        changed = self.wix.replace(
            b"            AllowAdvertise='no'",
            b"            ConfigurableDirectory='APPLICATIONFOLDER'\r\n"
            b"            AllowAdvertise='no'",
            1,
        )
        self.assertIn(
            "per-machine MSI must not expose a user-configurable install directory",
            validate_wix(changed),
        )

    def test_rejects_an_msi_macro_that_redirects_outside_program_files(self) -> None:
        changed = self.wix.replace(
            b'PlatformProgramFilesFolder = "ProgramFiles64Folder"',
            b'PlatformProgramFilesFolder = "WindowsFolder"',
            1,
        ).replace(
            b'PlatformProgramFilesFolder = "ProgramFilesFolder"',
            b'PlatformProgramFilesFolder = "WindowsFolder"',
            1,
        )

        self.assertIn(
            "MSI protected-directory macro differs from approved Program Files mapping",
            validate_wix(changed),
        )

    def test_rejects_an_approved_msi_mapping_hidden_in_dead_preprocessor_code(
        self,
    ) -> None:
        start = self.wix.index(b"<?if $(sys.BUILDARCH)")
        end = self.wix.index(b"<?endif ?>", start) + len(b"<?endif ?>")
        approved_policy = self.wix[start:end]
        changed = b"".join(
            [
                self.wix[:start],
                b"<?if 1 = 0 ?>\n",
                approved_policy,
                b"\n<?endif ?>\n",
                b"<?define PlatformProgramFilesFolder = WindowsFolder ?>",
                self.wix[end:],
            ]
        )

        self.assertIn(
            "MSI protected-directory macro differs from approved Program Files mapping",
            validate_wix(changed),
        )

    def test_rejects_dynamic_redirection_of_the_msi_application_directory(
        self,
    ) -> None:
        changed = self.wix.replace(
            b"    </Product>",
            b"        <SetDirectory Id='APPLICATIONFOLDER' "
            b"Value='[LocalAppDataFolder]Noter' Sequence='execute'>"
            b"1</SetDirectory>\r\n    </Product>",
            1,
        )

        self.assertNotEqual(changed, self.wix)
        self.assertIn(
            "MSI authoring differs from its reviewed source",
            validate_wix(changed),
        )

    def test_rejects_an_msi_without_third_party_notices(self) -> None:
        changed = self.wix.replace(b"ThirdPartyLicensesFile", b"MissingNoticeFile")
        self.assertIn(
            "MSI is missing third-party license inventory", validate_wix(changed)
        )

    def test_rejects_a_cargo_wix_version_that_is_not_the_msi_sequence(self) -> None:
        changed = self.manifest.replace('version = "0.0.10"', 'version = "0.0.4"', 1)
        self.assertIn(
            "cargo-wix version override must stay the numeric MSI package sequence",
            validate_manifest(changed),
        )

    def test_rejects_an_msi_without_a_monotonic_package_sequence(self) -> None:
        changed = self.wix.replace(b"Version='0.0.10'", b"Version='$(var.Version)'", 1)
        self.assertIn(
            "MSI package version differs from its monotonic release sequence",
            validate_wix(changed),
        )

    def test_rejects_ambiguous_same_version_msi_upgrades(self) -> None:
        changed = self.wix.replace(
            b"Schedule='afterInstallInitialize'",
            b"AllowSameVersionUpgrades='yes' Schedule='afterInstallInitialize'",
            1,
        )
        self.assertIn(
            "MSI must not permit ambiguous same-version upgrades",
            validate_wix(changed),
        )

    def test_rejects_missing_manual_drift_policy(self) -> None:
        changed = self.manifest.replace('allow-dirty = ["ci", "msi"]', "", 1)
        self.assertIn(
            "missing reviewed generated-file override", validate_manifest(changed)
        )

    def test_rejects_missing_archive_license_payload(self) -> None:
        changed = self.manifest.replace(
            'include = ["THIRD-PARTY-LICENSES.html", "assets/fonts/Inter-OFL.txt"]',
            "",
            1,
        )
        self.assertIn("missing archive license payload", validate_manifest(changed))

    def test_rejects_archive_notices_in_an_ignored_nested_table(self) -> None:
        include = (
            'include = ["THIRD-PARTY-LICENSES.html", "assets/fonts/Inter-OFL.txt"]'
        )
        changed = self.manifest.replace(include, "", 1)
        changed += f"\n[workspace.metadata.dist.artifacts.archives]\n{include}\n"
        self.assertIn("missing archive license payload", validate_manifest(changed))

    def test_rejects_reintroducing_an_uninventoried_musl_runtime(self) -> None:
        changed = self.manifest.replace(
            '"x86_64-unknown-linux-gnu",',
            '"x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl",',
            1,
        )
        self.assertIn(
            "cargo-dist targets differ from the approved release set",
            validate_manifest(changed),
        )

    def test_rejects_generic_sbom_generation(self) -> None:
        changed = self.manifest.replace(
            "cargo-cyclonedx = false", "cargo-cyclonedx = true", 1
        )
        self.assertIn(
            "cargo-dist generic SBOM generation must remain disabled",
            validate_manifest(changed),
        )

    def test_rejects_an_sbom_missing_from_the_dist_manifest(self) -> None:
        changed = self.manifest.replace(
            '    "noter_aarch64-apple-darwin.cdx.xml",\n', "", 1
        )
        self.assertIn(
            "cargo-dist manifest does not list the exact SBOM set",
            validate_manifest(changed),
        )

    def test_rejects_an_unreviewed_sbom_build_command(self) -> None:
        changed = self.manifest.replace(
            '["python", "scripts/generate_release_sboms.py"]',
            '["sh", "scripts/generate_release_sboms.sh"]',
            1,
        )
        self.assertIn(
            "cargo-dist does not use the reviewed SBOM generator",
            validate_manifest(changed),
        )

    def test_rejects_remote_fetches_in_the_sbom_generator(self) -> None:
        changed = (
            self.sbom_generator + '\nsubprocess.run(["curl", "example.invalid"])\n'
        )
        self.assertIn(
            "SBOM generator must not fetch remote content",
            validate_sbom_generator(changed),
        )


if __name__ == "__main__":
    unittest.main()
