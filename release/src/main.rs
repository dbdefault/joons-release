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
const NAMES: [&str; 1] = ["joons-release"];
fn filename(n: &str) -> String {
    format!("{n}{EXE_SUFFIX}")
}
fn digest(path: &Path) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(fs::read(path)?)))
}
fn identity() -> Value {
    json!({"product":"JOONS 3.0","module":"JOONS Release 261218","revision":REV,"commit":SHA,"os":OS,"arch":ARCH})
}
fn hashes(dir: &Path) -> Result<Value> {
    let mut obj = json!({});
    for n in NAMES {
        let f = filename(n);
        let p = dir.join(&f);
        ensure!(p.symlink_metadata()?.is_file(), "invalid file");
        obj[f] = json!(digest(&p)?);
    }
    Ok(obj)
}
fn verify(dir: &Path, pin: Option<&str>) -> Result<Value> {
    let path = dir.join("receipt.json");
    let hash = digest(&path)?;
    if let Some(p) = pin {
        ensure!(hash == p, "receipt mismatch")
    }
    let r: Value = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        r["os"] == OS
            && r["arch"] == ARCH
            && r["revision"] == REV
            && r["passed"] == true
            && r["files"] == hashes(dir)?,
        "build mismatch"
    );
    Ok(json!({"ok":true,"commit":r["commit"],"receipt":hash}))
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
async fn smoke(dir: &Path, sha: &str) -> Result<()> {
    let mut c = tokio::process::Command::new(dir.join(filename("joons-release")));
    c.arg("serve").kill_on_drop(true);
    let client = ()
        .serve(
            TokioChildProcess::builder(c)
                .process_tree_cleanup(true)
                .spawn()?
                .0,
        )
        .await?;
    let tools = client.list_all_tools().await?;
    ensure!(tools.len() == 2, "unexpected catalog");
    for id in ["release.info", "release.verify"] {
        ensure!(
            tools.iter().any(|t| t.name == id
                && t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true)),
            "missing {id}"
        );
        let r = client.call_tool(CallToolRequestParams::new(id)).await?;
        let v = r.structured_content.context("empty response")?;
        ensure!(
            r.is_error != Some(true)
                && match id {
                    "release.info" => v["commit"] == sha,
                    _ => v["ok"] == true && v["commit"] == sha,
                },
            "probe failed {id}"
        );
    }
    client.cancel().await?;
    Ok(())
}
async fn probe(dir: &Path, sha: &str) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(30), smoke(dir, sha)).await?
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
async fn ci() -> Result<Value> {
    let sha = head()?;
    let mut r = identity();
    r["commit"] = json!(sha);
    r["tree"] = json!(read("git", &["rev-parse", "HEAD^{tree}"])?);
    r["cargo"] = json!(read("cargo", &["-V"])?);
    r["rust"] = json!(read("rustc", &["-V"])?);
    let work = tempfile::tempdir()?;
    run(Command::new("git")
        .args(["clone", "--quiet", "--no-local", "."])
        .arg(work.path()))?;
    run(Command::new("git")
        .current_dir(work.path())
        .args(["checkout", "-q", "--detach", &sha]))?;
    let target = work.path().join("target");
    for action in ["test", "build"] {
        run(Command::new("cargo")
            .current_dir(work.path())
            .env("JOONS_BUILD_SHA", &sha)
            .env("CARGO_TARGET_DIR", &target)
            .args([action, "--release", "--workspace", "--locked"]))?;
    }
    let dir = target.join("release");
    r["files"] = hashes(&dir)?;
    r["passed"] = json!(true);
    r["checks"] = json!(["cargo test", "MCP list + two calls", "two activations"]);
    let tmp = tempfile::tempdir()?;
    for name in NAMES {
        let f = filename(name);
        fs::copy(dir.join(&f), tmp.path().join(f))?;
    }
    save(&tmp.path().join("receipt.json"), &r)?;
    fs::copy(work.path().join("LICENSE"), tmp.path().join("LICENSE"))?;
    probe(tmp.path(), &sha).await?;
    let sandbox = tempfile::tempdir()?;
    let pin = digest(&tmp.path().join("receipt.json"))?;
    apply(tmp.path(), sandbox.path(), &pin).await?;
    apply(tmp.path(), sandbox.path(), &pin).await?;
    ensure!(active(sandbox.path())?.1 == sha, "activation mismatch");
    ensure!(head()? == sha, "source changed");
    let dst = PathBuf::from(format!("dist/{sha}-{OS}-{ARCH}"));
    fs::create_dir_all("dist")?;
    fs::create_dir(&dst)?;
    for e in fs::read_dir(tmp.path())? {
        let e = e?;
        fs::copy(e.path(), dst.join(e.file_name()))?;
    }
    fs::copy("LICENSE", dst.join("LICENSE"))?;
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
    let r = verify(&dir, Some(pin))?;
    Ok((dir, r["commit"].as_str().context("commit")?.into()))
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
    let prev = if ptr.try_exists()? {
        active(&root)?;
        Some(serde_json::from_slice::<Value>(&fs::read(&ptr)?)?)
    } else {
        None
    };
    if !dir.try_exists()? {
        let tmp = tempfile::tempdir_in(&root)?;
        for f in NAMES
            .map(filename)
            .into_iter()
            .chain(["receipt.json".into(), "LICENSE".into()])
        {
            fs::copy(src.join(&f), tmp.path().join(&f))?;
        }
        verify(tmp.path(), Some(pin))?;
        fs::rename(tmp.path(), &dir)?;
    }
    verify(&dir, Some(pin))?;
    probe(&dir, r["commit"].as_str().context("missing sha")?).await?;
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
        let (d, s) = active(&root)?;
        probe(&d, &s).await
    }
    .await;
    if let Err(e) = post {
        if let Some(old) = prev {
            save(&ptr, &old)?;
            let (d, s) = active(&root)?;
            probe(&d, &s).await?;
        } else {
            fs::remove_file(&ptr)?;
        }
        writeln!(audit, "{}", json!({"rollback":pin}))?;
        return Err(e);
    }
    writeln!(audit, "{}", json!({"healthy":pin}))?;
    Ok(
        json!({"active":r,"mcpServers":{"joons-release":{"command":std::env::current_exe()?,"args":["start",root]}}}),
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
    Ci,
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
        Action::Ci => ci().await?,
        Action::Verify { dir, receipt } => {
            let r = verify(&dir, Some(&receipt))?;
            probe(&dir, r["commit"].as_str().context("commit")?).await?;
            r
        }
        Action::Apply { dir, root, confirm } => apply(&dir, &root, &confirm).await?,
        Action::Start { root } => {
            let (d, _) = active(&root)?;
            run(Command::new(d.join(filename("joons-release"))).arg("serve"))?;
            return Ok(());
        }
        Action::Publish {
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
            probe(&dir, &confirm).await?;
            let repo = "dbdefault/joons-release";
            ensure!(
                read("git", &["remote", "get-url", "--push", "origin"])?
                    == format!("https://github.com/{repo}.git"),
                "wrong origin"
            );
            run(Command::new("betterleaks").args(["git", "--redact", "."]))?;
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
    fn changed_bytes_rejected() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let d = tmp.path();
        for n in NAMES {
            fs::write(d.join(filename(n)), n)?;
        }
        let mut r = identity();
        r["files"] = hashes(d)?;
        r["passed"] = json!(true);
        save(&d.join("receipt.json"), &r)?;
        let pin = digest(&d.join("receipt.json"))?;
        verify(d, Some(&pin))?;
        assert!(verify(d, Some("bad")).is_err());
        fs::write(d.join(filename("joons-release")), "oops")?;
        assert!(verify(d, Some(&pin)).is_err());
        Ok(())
    }
    #[test]
    fn missing_current_fails() {
        assert!(active(tempfile::tempdir().unwrap().path()).is_err())
    }
}
