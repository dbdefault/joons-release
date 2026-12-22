use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::router::tool::ToolRouter,
    model::{
        CallToolRequestParams, CallToolResult, Implementation, ServerCapabilities, ServerConfig,
    },
    tool, tool_handler, tool_router,
    transport::{TokioChildProcess, stdio},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env::consts::{ARCH, EXE_SUFFIX, OS},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
const SHA: &str = env!("KIT_SHA");
const REV: &str = "261218";
mod manifest;
use manifest::Module;
fn filename(n: &str) -> String {
    format!("{n}{EXE_SUFFIX}")
}
fn digest(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
fn identity() -> Value {
    json!({"product":"JOONS 3.0","module":"JOONS Release 261218","revision":REV,"commit":SHA,"os":OS,"arch":ARCH})
}
fn hashes(dir: &Path, names: Vec<String>) -> Result<Value> {
    let mut obj = json!({});
    for f in names {
        let p = dir.join(&f);
        ensure!(p.symlink_metadata()?.is_file(), "invalid file");
        obj[f] = json!(digest(&p)?);
    }
    Ok(obj)
}
fn read_receipt(dir: &Path, pin: Option<&str>) -> Result<(Value, String)> {
    let bytes = fs::read(dir.join("receipt.json"))?;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    if let Some(p) = pin {
        ensure!(hash == p, "receipt mismatch")
    }
    Ok((serde_json::from_slice(&bytes)?, hash))
}
fn verify(dir: &Path, pin: Option<&str>) -> Result<Value> {
    let (r, hash) = read_receipt(dir, pin)?;
    let legacy = r.get("repository").is_none();
    ensure!(
        !legacy || !dir.join("module.json").try_exists()?,
        "unexpected manifest"
    );
    let module = Module::installed(dir)?;
    let files = if legacy {
        vec![filename(&module.executable)]
    } else {
        ensure!(
            r["repository"] == module.repository
                && r["module"] == module.module
                && r["executable"] == module.executable,
            "manifest mismatch"
        );
        module.files(&serde_json::from_value::<Vec<String>>(
            r["companions"].clone(),
        )?)?
    };
    ensure!(
        r["os"] == OS
            && r["arch"] == ARCH
            && r["revision"] == module.revision
            && r["passed"] == true
            && r["files"] == hashes(dir, files)?,
        "build mismatch"
    );
    let exe_name = filename(&module.executable);
    let source_ref = r["commit"]
        .as_str()
        .map(|c| format!("{}@{c}", module.repository));
    Ok(json!({
        "ok": true,
        "commit": r["commit"],
        "source_ref": source_ref,
        "revision": r["revision"],
        "receipt": hash,
        "executable": module.executable,
        "executable_sha256": r["files"].get(&exe_name).cloned().unwrap_or(Value::Null),
        "repository": module.repository
    }))
}
#[derive(Clone)]
struct Kit {
    tool_router: ToolRouter<Self>,
}
#[tool_handler(router=self.tool_router)]
impl ServerHandler for Kit {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("joons-release", REV))
    }
}
#[tool_router]
impl Kit {
    #[tool(
        name = "release.info",
        description = "Read release revision and commit.",
        annotations(read_only_hint = true)
    )]
    async fn info(&self) -> CallToolResult {
        CallToolResult::structured(identity())
    }
    #[tool(
        name = "release.verify",
        description = "Compare local binaries with the bundled receipt.",
        annotations(read_only_hint = true)
    )]
    async fn verified(&self) -> CallToolResult {
        match verify(std::env::current_exe().unwrap().parent().unwrap(), None) {
            Ok(v) if v["commit"] == SHA => CallToolResult::structured(v),
            _ => CallToolResult::structured_error(json!({"ok":false,"error":"UNVERIFIED_BUILD"})),
        }
    }
}
fn probe_arguments(module: &Module, suite: &Value) -> Result<Value> {
    let Some(cases) = suite.get("contracts").and_then(Value::as_array) else {
        if suite.get("tool").is_some() {
            anyhow::bail!(
                "field 'contracts' missing: release ci requires suite format (schema_version=1, args, contracts[]) rather than a single-object developer contract"
            );
        }
        anyhow::bail!(
            "field 'contracts' missing or not an array (release ci requires suite format with schema_version=1, explicit args, and contracts[])"
        );
    };
    ensure!(
        suite.get("schema_version") == Some(&json!(1)),
        "field 'schema_version' mismatch: expected 1, got {}",
        suite.get("schema_version").unwrap_or(&Value::Null)
    );
    let Some(suite_args) = suite.get("args") else {
        anyhow::bail!(
            "field 'args' missing: release ci requires explicit literal 'args' matching module.json (unlike developer's optional args)"
        );
    };
    ensure!(
        *suite_args == json!(module.args),
        "field 'args' mismatch: contract has {}, module.json has {}",
        suite_args,
        json!(module.args)
    );
    ensure!(
        cases.len() == module.tools.len(),
        "field 'contracts' length mismatch: contract has {} entries, module.json declares {} tools",
        cases.len(),
        module.tools.len()
    );
    let mut args = json!({});
    for tool in &module.tools {
        let case = cases
            .iter()
            .find(|c| c["tool"] == tool.id)
            .with_context(|| format!("missing contract {}", tool.id))?;
        let input = case["arguments"].as_object().context("invalid arguments")?;
        ensure!(
            case.get("metadata_only").unwrap_or(&Value::Bool(false)) == tool.metadata_only
                && (!tool.metadata_only || input.is_empty()),
            "contract access mismatch {}",
            tool.id
        );
        if !tool.metadata_only {
            args[&tool.id] = case["arguments"].clone();
        }
    }
    Ok(args)
}
async fn smoke(dir: &Path, pin: &str) -> Result<()> {
    let (receipt, _) = read_receipt(dir, Some(pin))?;
    let sha = receipt["commit"].as_str().context("missing sha")?;
    let module = Module::installed(dir)?;
    let mut c =
        tokio::process::Command::new(dir.canonicalize()?.join(filename(&module.executable)));
    c.args(&module.args)
        .env_clear()
        .env("JOONS_CONTRACT_PROBE", "1")
        .kill_on_drop(true);
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        c.env("SystemRoot", root)
            .env("TEMP", std::env::temp_dir())
            .env("TMP", std::env::temp_dir());
    }

    let client = ()
        .serve(
            TokioChildProcess::builder(c)
                .process_tree_cleanup(true)
                .spawn()?
                .0,
        )
        .await?;
    let tools = client.list_all_tools().await?;
    ensure!(tools.len() == module.tools.len(), "unexpected catalog");
    let mut calls = Vec::new();
    for tool in &module.tools {
        let id = tool.id.as_str();
        let entry = tools
            .iter()
            .find(|t| t.name == id)
            .with_context(|| format!("missing {id}"))?;
        let hints = entry
            .annotations
            .as_ref()
            .context("missing tool annotations")?;
        ensure!(
            hints.read_only_hint == Some(!tool.metadata_only),
            "access mismatch {id}"
        );
        let input = Value::Object(entry.input_schema.as_ref().clone());
        let validator = jsonschema::validator_for(&input)?;
        if tool.metadata_only {
            ensure!(
                hints.destructive_hint == Some(true) && tool.input_schema.as_ref() == Some(&input),
                "mutation contract mismatch {id}"
            );
        } else {
            let args = match receipt.get("probe_arguments") {
                Some(inputs) => &inputs[id],
                None => &json!({}),
            };
            ensure!(validator.is_valid(args), "invalid default arguments {id}");
            calls.push((id, args.as_object().context("invalid arguments")?.clone()));
        }
    }
    for (id, args) in calls {
        let r = client
            .call_tool(CallToolRequestParams::new(id.to_owned()).with_arguments(args))
            .await?;
        let v = r.structured_content.context("empty response")?;
        ensure!(
            r.is_error != Some(true)
                && match id {
                    "release.info" | "gateway.info" => v["commit"] == sha,
                    "release.verify" => v["ok"] == true && v["commit"] == sha,
                    _ => !v.is_null() && v["ok"] != false,
                },
            "probe failed {id}"
        );
    }
    client.cancel().await?;
    Ok(())
}
async fn probe(dir: &Path, pin: &str) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(30), smoke(dir, pin)).await?
}
fn read(bin: &str, args: &[&str]) -> Result<String> {
    let o = Command::new(bin).args(args).output()?;
    ensure!(o.status.success(), "{bin} failed");
    Ok(String::from_utf8(o.stdout)?.trim().into())
}
fn run(c: &mut Command) -> Result<()> {
    ensure!(c.status()?.success(), "command failed");
    Ok(())
}
fn head() -> Result<String> {
    ensure!(
        read("git", &["status", "--porcelain", "--untracked-files=all"])?.is_empty(),
        "dirty tree"
    );
    read("git", &["rev-parse", "HEAD"])
}
fn save(p: &Path, v: &Value) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(p.parent().unwrap())?;
    tmp.write_all(&serde_json::to_vec_pretty(v)?)?;
    tmp.as_file().sync_all()?;
    tmp.persist(p)?;
    Ok(())
}
async fn ci(companions: Vec<String>, contract: Option<String>) -> Result<Value> {
    let sha = head()?;
    let mut r = identity();
    r["commit"] = json!(sha);
    r["tree"] = json!(read("git", &["rev-parse", "HEAD^{tree}"])?);
    r["cargo"] = json!(read("cargo", &["-V"])?);
    r["rust"] = json!(read("rustc", &["-V"])?);
    let work = tempfile::tempdir()?;
    let dst = PathBuf::from(format!("dist/{sha}-{OS}-{ARCH}"));
    ensure_dist_dir_available(&dst)?;
    run(Command::new("git")
        .args(["clone", "--quiet", "--no-local", "."])
        .arg(work.path()))?;
    run(Command::new("git")
        .current_dir(work.path())
        .args(["checkout", "-q", "--detach", &sha]))?;
    let module = Module::read(work.path())?;
    if let Some(name) = contract {
        ensure!(
            Path::new(&name)
                .file_name()
                .is_some_and(|f| f == name.as_str()),
            "expected a contract filename"
        );
        let path = work.path().join(name);
        ensure!(path.symlink_metadata()?.is_file(), "invalid contract file");
        let suite = serde_json::from_slice(&fs::read(path)?)?;
        r["probe_arguments"] = probe_arguments(&module, &suite)?;
    }
    r["module"] = json!(module.module);
    r["repository"] = json!(module.repository);
    r["executable"] = json!(module.executable);
    r["revision"] = json!(module.revision);
    for args in [
        vec!["fmt", "--all", "--check"],
        vec![
            "clippy",
            "--workspace",
            "--locked",
            "--all-targets",
            "--release",
            "--",
            "-D",
            "warnings",
        ],
    ] {
        run(Command::new("cargo")
            .current_dir(work.path())
            .env("JOONS_BUILD_SHA", &sha)
            .env("CARGO_TARGET_DIR", work.path().join("target"))
            .args(args))?;
    }
    let target = work.path().join("target");
    for action in ["test", "build"] {
        run(Command::new("cargo")
            .current_dir(work.path())
            .env("JOONS_BUILD_SHA", &sha)
            .env("CARGO_TARGET_DIR", &target)
            .args([action, "--release", "--workspace", "--locked"]))?;
    }
    let dir = target.join("release");
    let tmp = tempfile::tempdir()?;
    let files = module.files(&companions)?;
    r["companions"] = json!(companions);
    for f in files.clone() {
        let base = match f.as_str() {
            "module.json" | "LICENSE" => work.path(),
            _ => dir.as_path(),
        };
        ensure!(
            base.join(&f).symlink_metadata()?.is_file(),
            "invalid artifact"
        );
        fs::copy(base.join(&f), tmp.path().join(f))?;
    }
    r["files"] = hashes(tmp.path(), files.clone())?;
    r["metadata_only"] = json!(
        module
            .tools
            .iter()
            .filter(|t| t.metadata_only)
            .map(|t| &t.id)
            .collect::<Vec<_>>()
    );
    r["passed"] = json!(true);
    r["checks"] = json!([
        "fmt",
        "clippy",
        "cargo test",
        "cargo build",
        "MCP catalog and calls",
        "two activations"
    ]);
    save(&tmp.path().join("receipt.json"), &r)?;
    let mut sums = String::new();
    for f in files.into_iter().chain(["receipt.json".into()]) {
        sums.push_str(&format!("{}  {f}\n", digest(&tmp.path().join(&f))?));
    }
    fs::write(tmp.path().join("SHA256SUMS"), sums)?;
    let sandbox = tempfile::tempdir()?;
    let pin = digest(&tmp.path().join("receipt.json"))?;
    probe(tmp.path(), &pin).await?;
    let first = apply(tmp.path(), sandbox.path(), &pin).await?;
    let ptr_first = fs::read(sandbox.path().join("current.json"))?;
    let second = apply(tmp.path(), sandbox.path(), &pin).await?;
    let ptr_second = fs::read(sandbox.path().join("current.json"))?;
    ensure!(ptr_first == ptr_second, "re-apply pointer changed");
    ensure!(
        first["mcpServers"] == second["mcpServers"],
        "re-apply launcher changed"
    );
    ensure!(active(sandbox.path())?.1 == pin, "activation mismatch");
    ensure!(head()? == sha, "source changed");
    ensure_dist_dir_available(&dst)?;
    fs::create_dir_all("dist")?;
    let stage = tempfile::tempdir_in("dist")?;
    for e in fs::read_dir(tmp.path())? {
        let e = e?;
        fs::copy(e.path(), stage.path().join(e.file_name()))?;
    }
    fs::rename(stage.path(), &dst)?;

    let mut result = verify(&dst, Some(&digest(&tmp.path().join("receipt.json"))?))?;
    result["dir"] = json!(dst);
    Ok(result)
}
fn active(root: &Path) -> Result<(PathBuf, String)> {
    let v: Value = serde_json::from_slice(&fs::read(root.join("current.json"))?)?;
    let pin = v["receipt"].as_str().context("no receipt")?;
    ensure!(
        pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid pin"
    );
    let dir = root.join(pin);
    verify(&dir, Some(pin))?["commit"]
        .as_str()
        .context("commit")?;
    Ok((dir, pin.into()))
}
fn ensure_dist_dir_available(dst: &Path) -> Result<()> {
    ensure!(
        !dst.try_exists()?,
        "output directory already exists (refusing to overwrite or build conflicting profile for same commit): {}",
        dst.display()
    );
    Ok(())
}

async fn apply(src: &Path, root: &Path, pin: &str) -> Result<Value> {
    let r = verify(src, Some(pin))?;
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let lock = fs::File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join("deploy.lock"))?;
    lock.try_lock()?;
    let dir = root.join(pin);
    let ptr = root.join("current.json");
    let source = std::env::current_exe()?;
    let launcher_hash = digest(&source)?;
    let launcher = root.join(filename(&format!("launcher-{launcher_hash}")));
    if !launcher.try_exists()? {
        fs::copy(&source, &launcher)?;
    }
    ensure!(
        launcher.symlink_metadata()?.is_file() && digest(&launcher)? == launcher_hash,
        "launcher mismatch"
    );
    let prev = if ptr.try_exists()? {
        let (old, _) = active(&root)?;
        ensure!(
            Module::installed(&old)?.repository == r["repository"],
            "different module in installation root"
        );
        Some(serde_json::from_slice::<Value>(&fs::read(&ptr)?)?)
    } else {
        None
    };
    if !dir.try_exists()? {
        let tmp = tempfile::tempdir_in(&root)?;
        let files = if src.join("module.json").try_exists()? {
            let (receipt, _) = read_receipt(src, Some(pin))?;
            Module::read(src)?.files(&serde_json::from_value::<Vec<String>>(
                receipt["companions"].clone(),
            )?)?
        } else {
            vec![filename("joons-release"), "LICENSE".into()]
        };
        for f in files.into_iter().chain(["receipt.json".into()]) {
            fs::copy(src.join(&f), tmp.path().join(&f))?;
        }
        verify(tmp.path(), Some(pin))?;
        fs::rename(tmp.path(), &dir)?;
    }
    verify(&dir, Some(pin))?;
    probe(&dir, pin).await?;
    let mut audit = fs::File::options()
        .create(true)
        .append(true)
        .open(root.join("history.jsonl"))?;
    writeln!(
        audit,
        "{}",
        json!({"switch":r,"previous":prev,"time":std::time::SystemTime::now()})
    )?;
    save(&ptr, &r)?;
    let post = async {
        let (d, current_pin) = active(&root)?;
        probe(&d, &current_pin).await
    }
    .await;
    if let Err(e) = post {
        if let Some(old) = prev {
            save(&ptr, &old)?;
            let (d, previous_pin) = active(&root)?;
            probe(&d, &previous_pin).await?;
        } else {
            fs::remove_file(&ptr)?;
        }
        writeln!(audit, "{}", json!({"rollback":pin}))?;
        return Err(e);
    }
    writeln!(audit, "{}", json!({"healthy":pin}))?;
    Ok(
        json!({"active":r,"mcpServers":{(r["executable"].as_str().context("module")?):{"command":launcher,"args":["start",root]}}}),
    )
}
#[derive(Parser)]
#[command(version=REV)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Serve,
    Info,
    Ci {
        #[arg(long = "include-bin")]
        companions: Vec<String>,
        #[arg(long)]
        contract: Option<String>,
    },
    Verify {
        dir: PathBuf,
        #[arg(long)]
        receipt: String,
    },
    Apply {
        dir: PathBuf,
        root: PathBuf,
        #[arg(long)]
        confirm: String,
    },
    Start {
        root: PathBuf,
    },
    Publish {
        #[arg(long)]
        repository: String,
        dir: PathBuf,
        #[arg(long)]
        confirm: String,
        #[arg(long)]
        receipt: String,
    },
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let v = match Cli::parse().action {
        Action::Serve => {
            Kit {
                tool_router: Kit::tool_router(),
            }
            .serve(stdio())
            .await?
            .waiting()
            .await?;
            return Ok(());
        }
        Action::Info => identity(),
        Action::Ci {
            companions,
            contract,
        } => ci(companions, contract).await?,
        Action::Verify { dir, receipt } => {
            let r = verify(&dir, Some(&receipt))?;
            probe(&dir, &receipt).await?;
            r
        }
        Action::Apply { dir, root, confirm } => apply(&dir, &root, &confirm).await?,
        Action::Start { root } => {
            let (d, _) = active(&root)?;
            let module = Module::installed(&d)?;
            run(Command::new(d.join(filename(&module.executable))).args(module.args))?;
            return Ok(());
        }
        Action::Publish {
            repository,
            dir,
            confirm,
            receipt,
        } => {
            let r = verify(&dir, Some(&receipt))?;
            ensure!(
                head()? == confirm
                    && r["commit"] == confirm
                    && read("git", &["log", "-1", "--format=%B"])?.contains("[skip ci]"),
                "approval mismatch"
            );
            probe(&dir, &receipt).await?;
            let repo = &repository;
            ensure!(
                r["repository"] == repository
                    && Module::read(Path::new("."))?.repository == repository,
                "repository approval mismatch"
            );
            ensure!(
                digest(Path::new("module.json"))? == digest(&dir.join("module.json"))?,
                "manifest mismatch"
            );
            ensure!(
                read("git", &["remote", "get-url", "--push", "--all", "origin"])?
                    == format!("https://github.com/{repo}.git"),
                "wrong origin"
            );
            run(Command::new("betterleaks").args(["git", "--redact", "."]))?;
            ensure!(head()? == confirm, "source changed");
            run(Command::new("git").args([
                "push",
                "origin",
                &format!("{confirm}:refs/heads/main"),
            ]))?;
            ensure!(
                read(
                    "gh",
                    &["api", &format!("repos/{repo}/commits/main"), "--jq", ".sha"]
                )? == confirm,
                "remote mismatch"
            );
            r
        }
    };
    println!("{v}");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ci_accepts_explicit_contract() {
        Cli::try_parse_from(["release", "ci", "--contract", "files.contract.json"]).unwrap();
    }
    #[test]
    fn only_read_only_inputs_are_carried_into_receipts() -> Result<()> {
        let mut doc: Value = serde_json::from_str(include_str!("../../module.json"))?;
        doc["tools"][1]["metadata_only"] = json!(true);
        doc["tools"][1]["input_schema"] = json!({"type":"object"});
        let module = Module::parse(&serde_json::to_vec(&doc)?)?;
        let mut suite = json!({"schema_version":1,"args":module.args,"contracts":[
            {"tool":module.tools[1].id,"arguments":{},"metadata_only":true},
            {"tool":module.tools[0].id,"arguments":{"path":"."}}
        ]});
        let args = probe_arguments(&module, &suite)?;
        assert_eq!(args, json!({(module.tools[0].id.clone()):{"path":"."}}));
        suite["contracts"][0]["arguments"] = json!({"path":"."});
        assert!(probe_arguments(&module, &suite).is_err());
        suite["contracts"][0] = suite["contracts"][1].clone();
        assert!(probe_arguments(&module, &suite).is_err());
        Ok(())
    }
    #[test]
    fn changed_bytes_rejected() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let d = tmp.path();
        fs::write(d.join(filename("joons-release")), "joons-release")?;
        let mut r = identity();
        r["files"] = hashes(d, vec![filename("joons-release")])?;
        r["passed"] = json!(true);
        save(&d.join("receipt.json"), &r)?;
        let pin = digest(&d.join("receipt.json"))?;
        let verified = verify(d, Some(&pin))?;
        assert!(verified["source_ref"].as_str().unwrap_or("").contains('@'));
        assert!(verified["revision"].as_str().is_some());
        assert!(verified["executable_sha256"].as_str().is_some());
        assert!(verify(d, Some("bad")).is_err());
        fs::write(d.join(filename("joons-release")), "oops")?;
        assert!(verify(d, Some(&pin)).is_err());
        Ok(())
    }
    #[test]
    fn mixed_metadata_requires_schema_and_safe_probe() -> Result<()> {
        let mut m: Value = serde_json::from_str(include_str!("../../module.json"))?;
        m["tools"][1]["metadata_only"] = json!(true);
        assert!(Module::parse(&serde_json::to_vec(&m)?).is_err());
        m["tools"][1]["input_schema"] = json!({"type":"object"});
        let parsed = Module::parse(&serde_json::to_vec(&m)?)?;
        assert_eq!(parsed.tools.iter().filter(|t| !t.metadata_only).count(), 1);
        m["tools"][0]["metadata_only"] = json!(true);
        m["tools"][0]["input_schema"] = json!({"type":"object"});
        assert!(Module::parse(&serde_json::to_vec(&m)?).is_err());
        Ok(())
    }
    #[test]
    fn manifest_bounds() -> Result<()> {
        let mut doc: Value = serde_json::from_str(include_str!("../../module.json"))?;
        doc["executable"] = json!("joons-demo");
        doc["repository"] = json!("sample/joons-demo");
        let m = Module::parse(&serde_json::to_vec(&doc)?)?;
        assert!(m.files(&["../escape".into()]).is_err());
        assert!(m.files(&["joons-demo".into()]).is_err());
        assert!(m.files(&["example".into()])?.contains(&filename("example")));
        for (k, bad) in [
            ("args", json!(["run"])),
            ("repository", json!("sample/joons-other")),
            ("executable", json!("../escape")),
            ("tools", json!([])),
        ] {
            let mut altered = doc.clone();
            altered[k] = bad;
            assert!(Module::parse(&serde_json::to_vec(&altered)?).is_err());
        }
        doc["tools"][1]["id"] = doc["tools"][0]["id"].clone();
        assert!(Module::parse(&serde_json::to_vec(&doc)?).is_err());
        Ok(())
    }
    #[test]
    fn missing_current_fails() {
        assert!(active(tempfile::tempdir().unwrap().path()).is_err())
    }
}

#[cfg(test)]
mod dist_collision_tests {
    use super::*;

    #[test]
    fn refuses_existing_dist_output_directory_before_build() {
        let tmp = tempfile::tempdir().unwrap();
        let existing = tmp.path().join("abc-linux-x86_64");
        fs::create_dir(&existing).unwrap();
        assert!(ensure_dist_dir_available(&existing).is_err());

        let fresh = tmp.path().join("def-linux-x86_64");
        assert!(ensure_dist_dir_available(&fresh).is_ok());
    }

    #[test]
    fn probe_arguments_reports_field_specific_format_and_args_errors() {
        let module: Module = serde_json::from_str(include_str!("../../module.json")).unwrap();

        let single_obj = json!({"tool": "release.info", "arguments": {}, "expected": {"ok": true}});
        let err_single = probe_arguments(&module, &single_obj)
            .unwrap_err()
            .to_string();
        assert!(
            err_single.contains("single-object developer contract"),
            "{err_single}"
        );

        let missing_args = json!({
            "schema_version": 1,
            "contracts": [
                {"tool": "release.info", "arguments": {}},
                {"tool": "release.verify", "arguments": {}}
            ]
        });
        let err_missing = probe_arguments(&module, &missing_args)
            .unwrap_err()
            .to_string();
        assert!(
            err_missing.contains("field 'args' missing"),
            "{err_missing}"
        );

        let wrong_args = json!({
            "schema_version": 1,
            "args": ["mcp"],
            "contracts": [
                {"tool": "release.info", "arguments": {}},
                {"tool": "release.verify", "arguments": {}}
            ]
        });
        let err_wrong = probe_arguments(&module, &wrong_args)
            .unwrap_err()
            .to_string();
        assert!(err_wrong.contains("field 'args' mismatch"), "{err_wrong}");

        let valid = json!({
            "schema_version": 1,
            "args": ["serve"],
            "contracts": [
                {"tool": "release.info", "arguments": {"k": "v"}},
                {"tool": "release.verify", "arguments": {}}
            ]
        });
        let ok = probe_arguments(&module, &valid).unwrap();
        assert_eq!(ok["release.info"]["k"], "v");
    }
}
