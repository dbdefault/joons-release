# JOONS Release maintainer manual

This manual covers source revision 261218. Read [AGENTS.md](AGENTS.md) and the [README](README.md). Examples describe operator workflows; they do not imply a build, publish or deployment occurred. Keep credentials, inventories, private logs and build outputs out of commits.

## Architecture and trust boundaries

[release/src/main.rs](release/src/main.rs) contains CLI handling, `verify`, `smoke`, CI, activation and the two MCP tools. [release/src/manifest.rs](release/src/manifest.rs) validates module metadata; [the module schema](release/module.schema.json) describes the version 1 manifest. The [manifest](module.json) declares this module's own MCP surface.

`release.info` and `release.verify` accept `{}` and are read-only; changes are operator CLI operations. Developer owns detailed behavioral contracts. Release packages a clean commit, probes the declared catalog and safe default calls, writes a receipt and manages a local installation. Deploy coordinates hosts and delegates local activation to a trusted target-side Release. Neither a receipt nor `SHA256SUMS` authenticates the publisher; obtain the receipt digest separately from a trusted channel. Verification and probes execute trusted candidate code.

## Setup and contracts

Use a clean Git checkout, Git, Rust edition 2024 support, Cargo and a native linker. The documented bootstrap is `cargo build --release --workspace --locked`; a bootstrap binary is not itself the distribution package. For another module, run an absolute path to Release from that module's root. The workspace needs `module.json`, `Cargo.lock` and `LICENSE`; repository basename and executable must match. Supported native targets are Linux and Windows x86_64. Include companion Cargo binaries explicitly, for example:

```sh
/absolute/path/joons-release ci --include-bin example
```

`ci` refuses a dirty tree and an existing output directory. It clones the exact commit locally, runs formatting, Clippy with warnings denied, locked tests and release build, probes the complete MCP catalog and safe calls, then tests activation twice in a temporary directory. Its last JSON line supplies `dir`, `commit` and `receipt`. Receipts bind module metadata, binaries and license to commit and platform; `SHA256SUMS` covers package files and receipt. Keep the entire package together.

Each normal tool needs a safe probe and read-only annotation. Inputs default to `{}`. With `--contract NAME`, CI reads a reviewed Developer v1 suite from the committed repository root. Its serve arguments, IDs and access classifications must match. Only public read-only fixtures belong in `probe_arguments` in the receipt. Mixed version 1 manifests can declare mutation tools as `metadata_only` with exact `input_schema`, `readOnlyHint=false` and `destructiveHint=true`. They are checked but not called, and skipped IDs are recorded in the receipt. At least one safe call is required.

## Synthetic local walkthrough

Use a disposable, clean synthetic repository and a trusted binary; do not use private data. These commands are examples for a separately authorized local exercise, not a live rollout:

```sh
/absolute/path/joons-release ci
/absolute/path/joons-release verify YOUR_BUILD_DIR --receipt YOUR_RECEIPT_SHA256
```

Replace placeholders with the output directory and independently trusted receipt digest. Verify reports `ok`, commit and receipt; compare the commit with `git rev-parse HEAD`. The CLI also starts the candidate for MCP calls. `release.verify` checks its own neighboring receipt and embedded commit, returning `UNVERIFIED_BUILD` if they disagree; local verification assumes the surrounding installation is trusted.

## Activation, upgrade and rollback

Only an authorized operator should activate or publish. In a dedicated access-controlled root, `apply YOUR_BUILD_DIR INSTALL_ROOT --confirm YOUR_RECEIPT_SHA256` locks the root, copies into a hash-specific slot, probes, switches `current.json`, and probes again. On post-switch failure it restores and checks the previous pointer; on first installation there is no previous version. Inspect `history.jsonl` and the actual error. Keep the hash-named launcher and previous slots while clients or recovery need them.

The `mcpServers` entry returned by apply uses the stable launcher. `start` verifies the current slot before launching; existing sessions retain their original process, so reconnect after a switch. For an external client failure stop rollout and, as an operator, apply the previous slot using its trusted receipt digest, then reconnect and verify both tools. Apply is local activation, not multi-host coordination. Publication requires a separate explicit operator action and prerequisites in the README; do not treat CI output as published.

## Failure matrix

| Symptom | Next investigation |
|---|---|
| Dirty tree or output exists | Inspect checkout and destination; preserve existing output rather than overwriting it. |
| Manifest or catalog mismatch | Compare repository basename, executable, full tool IDs, annotations and probe inputs with the manifest and server schemas. |
| Receipt mismatch or `UNVERIFIED_BUILD` | Compare the independently trusted receipt digest, package contents, platform, revision and embedded commit; do not replace the pin merely to pass. |
| Candidate probe fails | Inspect stdio framing, safe responses and candidate dependencies. A probe runs code: trust the package first. |
| Post-switch probe or client fails | Stop rollout; inspect pointer and history, then follow the operator rollback procedure above. First installation has no earlier pointer to restore. |
| Publish rejected | Inspect the README's clean-commit, `[skip ci]`, origin, repository, Betterleaks and receipt requirements; do not bypass them. |

## Compatibility and repair checks

Legacy 261218 Release packages without `module.json` remain verifiable; rebuild with the manifest before publication. Older Developer/Release checkers reject extended mixed contracts; upgrade compatible checkers together. `JOONS_CONTRACT_PROBE=1` selects an isolated configuration on supporting servers, not a live OAuth or deployment certification.

For a repair, reproduce and inspect the relevant source before changing it. [AGENTS.md](AGENTS.md) calls for `cargo fmt --all --check`, `cargo test --locked --workspace` and the README CI command on an isolated branch. CI itself builds and executes code and changes local output; run only when authorized. Report the tested commit, target, receipt, actual results and unverified live behavior.

## Complete CLI and MCP reference

These forms come from `Action` in [release/src/main.rs](release/src/main.rs); consult `--help` on the actual installed revision. Positional paths and digests are placeholders, not existing artifacts.

```text
joons-release serve
joons-release info
joons-release ci [--include-bin NAME ...] [--contract NAME]
joons-release verify DIR --receipt RECEIPT_SHA256
joons-release apply DIR ROOT --confirm RECEIPT_SHA256
joons-release start ROOT
joons-release publish DIR --repository OWNER/REPOSITORY --confirm FULL_COMMIT_SHA --receipt RECEIPT_SHA256
```

`info` prints the identity object with `product`, `module`, `revision`, `commit`, `os`, and `arch`. `serve` waits for MCP over stdio. `release.info` returns that identity for `{}`. `release.verify` accepts `{}`, looks beside the running executable for its receipt, and returns `ok`, `commit`, `receipt`, `executable`, and `repository` when its local checks and embedded commit agree; otherwise it returns a structured error `{"ok":false,"error":"UNVERIFIED_BUILD"}`. Unlike the CLI `verify`, this tool is not passed an independently trusted receipt digest and does not perform the CLI's separate candidate smoke probe.

`verify DIR --receipt ...` first checks the pinned receipt and artifacts and then probes the candidate. `apply` returns `active` and `mcpServers` on success. `start ROOT` checks the selected slot and runs its executable using manifest args. Only the CLI has `ci`, `apply`, `start`, and `publish`; exposing them as read-only MCP tools would cross the intended boundary.

Build dependencies listed in [release/Cargo.toml](release/Cargo.toml) include `rmcp`, `serde`, `tokio`, `serde_json`, `clap`, `anyhow`, `sha2`, `tempfile`, and `jsonschema`. CI also requires Cargo's fmt and Clippy components, Git, a native linker and the module's own build dependencies. Publish additionally requires Betterleaks and authenticated `gh`; publishing is a separate privileged operator action.

## Worked synthetic package and verification

For a future authorized exercise use a clean synthetic repository whose basename, manifest repository and executable all agree. Start from a trusted bootstrap Release. For a Developer-like module with a companion, a packaging command is:

```sh
/absolute/path/joons-release ci --include-bin example
```

The final JSON object contains a `dir`, `commit`, `receipt`, `executable`, `repository`, and `ok:true`; the commit and digest depend on the actual build and must not be fabricated. CI produces a receipt, `SHA256SUMS`, manifest, license, primary binary and requested companion. Compare its commit to the synthetic checkout's `git rev-parse HEAD`; independently carry the receipt digest. Given those actual values:

```sh
/absolute/path/joons-release verify YOUR_BUILD_DIR --receipt YOUR_RECEIPT_SHA256
```

Expected result is `ok:true`, the same trusted receipt digest and expected commit, after the candidate's MCP smoke call. As a negative regression in a disposable copy, change an artifact byte while retaining the original independently supplied receipt digest: `verify` must fail with `build mismatch`, not return `ok:true`. Altering only the supplied digest instead reaches `receipt mismatch`. Never modify a production package to run this exercise. These expected outcomes are derived from `verify` and the `changed_bytes_rejected` test, not a claim that this exercise was run.

## Evidence → source → repair → regression

| Evidence | Affected source | Repair and next authorized check |
|---|---|---|
| `dirty tree` | `head` checks tracked and untracked status in [release/src/main.rs](release/src/main.rs). | Identify and preserve changes; use an appropriate clean checkout. Rerun CI without deleting or hiding someone else's work. |
| `receipt mismatch` | `verify` hashes `receipt.json` against supplied pin. | Obtain the intended receipt and trusted pin independently; do not substitute the observed hash without verifying provenance. Repeat verify with the correct complete package; wrong pin must still fail. |
| `build mismatch` | `verify` compares OS, architecture, revision, `passed`, and hashes. | Identify mismatched file or target; restore a complete trusted package for the correct platform. Repeat valid and altered-artifact checks. |
| `unexpected catalog`, `missing <id>`, `access mismatch <id>` | `smoke` compares manifest against live tool list and annotations. | Fix the actual manifest/server disagreement after reviewing access. Repeat Developer's complete suite and Release CI; ensure unexpected IDs still fail. |
| `mutation contract mismatch <id>` or `invalid default arguments <id>` | `smoke` requires exact mutation schema/annotations or valid safe input. | Check the reviewed manifest and `--contract` fixtures. Never weaken required fields or access classifications. |
| `different module in installation root` | `apply` verifies the old slot and checks repository identity. | Use the correct dedicated root for that module; repeat in an isolated root and confirm cross-module use still fails. |
| `launcher mismatch` or lock acquisition failure | `apply` checks launcher bytes and `deploy.lock`. | Investigate the trusted launcher or active owner of the lock; do not force unlock or overwrite. Recheck after resolving the actual cause. |
| `UNVERIFIED_BUILD` | `Kit::verified` calls local `verify` and compares the embedded build commit. | Inspect receipt location, artifact bytes and build identity, then independently verify the trusted package. Rerun both CLI verify and MCP `release.verify`. |

## Precise activation failure states

`apply` checks the source receipt before creating the root and acquires `deploy.lock` before staging. It validates any existing pointer and repository, then verifies and probes the selected slot before changing `current.json`. A pre-switch error is not evidence that a new slot became active; a partially prepared slot or launcher may still exist. Inspect the actual root rather than removing it.

After writing the switch event and pointer, the post-switch `active` and probe can fail. If a prior pointer exists, `apply` writes it back, verifies the old slot and probes it before writing the rollback event. If restoration or the old-slot probe itself fails, the function returns that error before the rollback audit entry; do not infer healthy rollback from a pointer write or missing audit line. On first install, it removes the pointer instead; a removal failure is also an error. A failure writing `healthy` after a successful probe can leave the new pointer active despite the command failing. In all ambiguous cases stop rollout, inspect `current.json`, trusted slot receipt and `history.jsonl`, and have the operator verify the actual client behavior before deciding the next action.

For a previously healthy external client that fails after a successful apply, automatic post-switch rollback is no longer guaranteed: the operator must explicitly apply the previously verified slot with its own trusted receipt, reconnect clients and check identity and `release.verify`. If that rollback fails, retain evidence and stop; never claim recovery based solely on a requested action. Existing processes continue to use the binary they started with.

## GitHub branch, review, evidence and revert

For an authorized change, create a separate branch from the intended base using GitHub's branch selector, edit the scoped files, review the diff and commit with `[skip ci]` per [AGENTS.md](AGENTS.md). Open a pull request to the intended base and describe receipt, manifest and activation impact. Review and merge require the appropriate authorization; a PR is not a package or a deployment.

Inspect the PR Checks and conversation for actual check names, tested commit, logs and conclusions. No GitHub workflow is present in this source snapshot; `[skip ci]` may skip hosted checks, and absent or skipped checks are not passes. GitHub-only editing cannot prove the required native formatting, locked tests and Release CI: obtain actual command output and exit status, platform, tested commit and receipt from an authorized native runner, or report these as unverified. CI builds, executes candidate code and creates local output.

For an authorized source rollback, use the merged PR's GitHub **Revert** button if available, review the generated revert PR and its actual evidence, and merge only with approval. If unavailable, have an authorized maintainer prepare a revert branch and PR rather than rewriting shared history. A source revert neither replaces a published package nor changes active slots: an operator must separately verify and apply the previous trusted slot and receipt, then check the live client.
