# Contributor guide

Keep this repository independently buildable. Use English for documentation, manifests and tool descriptions. Only release.info and release.verify belong in the read-only MCP catalog. Keep operator actions behind the CLI. Never commit credentials, host inventories, private logs or local builds.

Use a separate branch per change. Run cargo fmt --all --check, cargo test --locked --workspace and the CI command in the README. Include [skip ci] in commits. Report the tested commit, target and receipt. Only maintainers publish or deploy.

## Working discipline

Adapted from [obra/superpowers](https://github.com/obra/superpowers) (MIT), trimmed to what JOONS does not already cover. These are working habits for the AI doing the change, not runtime code. Do not install the full bootstrap or a subagent-per-task workflow; execution stays with one owner end to end, and small fixes do not need a design document.

### Systematic debugging

For any bug, test failure, or unexpected behavior, do not patch the symptom first. Reproduce it, read the actual error and the code path that produced it, compare with a working path, and state one root-cause hypothesis before changing code. Fix the cause, then re-run the reproduction and the affected tests. If three fixes fail, stop and question the design instead of stacking a fourth patch. A relayed "fixed" report is not evidence; re-measure on the real target.

### Verification before completion

Never claim done, fixed, deployed, or passing without fresh evidence from this session: run the check, read its full output and exit code, and quote the result. For JOONS that means fmt, clippy, locked tests, and a real MCP call on the deployed target, not only a build. Separate verified facts from relayed reports in every status message, and name what was not verified.

### Code review

Before merging, review the whole diff against the request: scope creep, contract or schema changes, approval and secret boundaries, and missing tests. Report findings by severity; critical findings block the merge. When receiving review, verify each point against the code before applying it; do not agree performatively, and push back with evidence when a suggestion is wrong for this codebase.

### Tests first, lightly

For new behavior, write the failing contract or unit test first and watch it fail for the right reason, then implement the minimum that passes. Pure-program wrappers need a contract test with a missing-program error case. Do not delete working code to satisfy a ritual; the point is a test that would have caught the defect.

