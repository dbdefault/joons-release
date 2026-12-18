# Contributor guide

Keep this repository independently buildable. Use English for documentation, manifests and tool descriptions. Only release.info and release.verify belong in the read-only MCP catalog. Keep operator actions behind the CLI. Never commit credentials, host inventories, private logs or local builds.

Use a separate branch per change. Run cargo fmt --all --check, cargo test --locked --workspace and the CI command in the README. Include [skip ci] in commits. Report the tested commit, target and receipt. Only maintainers publish or deploy.
