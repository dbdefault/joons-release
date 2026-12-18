# JOONS Release

A standalone Rust CLI and stdio MCP server for building, verifying and activating JOONS Release. Its two read-only tools report the running revision and check the installed binary. Operators run all changes from the CLI.

[Download 261218](https://github.com/dbdefault/joons-release/releases/tag/261218) · [MIT license](LICENSE) · [Tool manifest](module.json)

## Install a verified package

Download the archive for your OS. Compare its SHA-256 with the release notes **before** running any binary. Extract it into a trusted, access-controlled directory. Keep the executable, LICENSE and receipt.json together. Use the receipt hash from the release notes for the commands below.

Linux (x86-64)

```sh
sha256sum joons-release-261218-linux-x86_64.zip
unzip joons-release-261218-linux-x86_64.zip -d kit
cd kit
./joons-release verify . --receipt YOUR_RECEIPT_SHA256
./joons-release apply . "$HOME/.local/share/joons-release" --confirm YOUR_RECEIPT_SHA256
```

Windows (x64 PowerShell)

```powershell
Get-FileHash .\joons-release-261218-windows-x86_64.zip
Expand-Archive .\joons-release-261218-windows-x86_64.zip .\kit
Set-Location .\kit
.\joons-release.exe verify . --receipt YOUR_RECEIPT_SHA256
.\joons-release.exe apply . "$env:LOCALAPPDATA\joons-release" --confirm YOUR_RECEIPT_SHA256
```

Use a dedicated installation root. The receipt pins the platform, build commit and executable hash. Keep the expected hash outside the installation. These checks detect differences against the supplied hash. They do not authenticate the publisher.

## Connect an AI client

For a single version, merge this entry into the client's MCP configuration. Replace the command with an absolute path. Windows paths in JSON use doubled backslashes and the .exe suffix.

```json
{
  "mcpServers": {
    "joons-release": {
      "command": "/absolute/path/kit/joons-release",
      "args": ["serve"]
    }
  }
}
```

For version switching, use the mcpServers entry printed by apply instead. Keep the launcher executable at its configured path. The start command checks current.json, verifies the selected slot and starts that server. Reconnect after switching versions. Existing sessions keep their original process.

| Tool | Arguments | Check |
|---|---|---|
| release.info | {} | Compare commit, OS and architecture with the intended release. |
| release.verify | {} | Expect ok=true and compare receipt with the trusted hash. |

A local receipt check assumes the surrounding installation is trusted. A missing or mismatched receipt returns UNVERIFIED_BUILD. No network listener or shell tool is exposed.

## Build from source

Use a clean Git checkout, Rust with edition 2024 support, Cargo, a native linker and Git. Work in the repository root. Only build trusted commits. Cargo builds can execute code.

```sh
git clone https://github.com/dbdefault/joons-release.git
cd joons-release
cargo build --release --workspace --locked
./target/release/joons-release ci
```

The first binary is a bootstrap build. Use the directory printed by ci for distribution. The command clones the exact commit locally, runs locked tests and builds, records the Git tree and toolchain, checks the two tools over stdio, then tests activation twice in a temporary directory. The last JSON line contains dir, commit and receipt. The command refuses dirty trees and existing output folders. Move a previous output aside before repeating the same build. The current profile builds this repository's own Release package.

## Publish and recover

Maintainers can run the following command with an authenticated GitHub CLI and Betterleaks on PATH. Review all tracked files and history first.

```sh
./target/release/joons-release publish DIR --confirm FULL_COMMIT_SHA --receipt YOUR_RECEIPT_SHA256
```

The command checks the clean local commit, receipt, actual MCP calls, [skip ci] marker and exact HTTPS push origin. It runs Betterleaks, pushes the approved commit to dbdefault/joons-release main without force and compares the GitHub commit. Create a tag and upload archives separately with GitHub CLI. Include a receipt hash per platform.

Roll out one host at a time. Apply locks the root, copies files into a hash-specific directory, probes the candidate, switches current.json and probes again. If the second probe fails, the previous pointer is restored and checked. A first installation has no previous version. Inspect history.jsonl for switch and rollback events. If an external client fails, stop the rollout and repeat apply with the previous slot and its trusted receipt hash. Reconnect and check both tools before continuing. Slots remain on disk until the operator removes them.
