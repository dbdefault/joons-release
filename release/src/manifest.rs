use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Module {
    pub module: String,
    pub revision: String,
    pub repository: String,
    pub executable: String,
    pub args: Vec<String>,
    pub tools: Vec<Tool>,
}
#[derive(Deserialize)]
pub struct Tool {
    pub id: String,
    #[serde(default)]
    pub metadata_only: bool,
    pub input_schema: Option<Value>,
}

impl Module {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let doc: Value = serde_json::from_slice(data)?;
        let schema: Value = serde_json::from_str(include_str!("../module.schema.json"))?;
        ensure!(
            jsonschema::validator_for(&schema)?.is_valid(&doc),
            "invalid module.json"
        );
        let m: Self = serde_json::from_value(doc)?;
        ensure!(
            m.repository.split_once('/').map(|p| p.1) == Some(m.executable.as_str()),
            "repository mismatch"
        );
        let mut ids = std::collections::HashSet::new();
        ensure!(m.tools.iter().all(|t| ids.insert(&t.id)), "duplicate tool");
        ensure!(
            m.tools.iter().any(|t| !t.metadata_only),
            "no read-only probe"
        );
        Ok(m)
    }
    pub fn read(dir: &Path) -> Result<Self> {
        Self::parse(&fs::read(dir.join("module.json"))?)
    }
    pub fn installed(dir: &Path) -> Result<Self> {
        if dir.join("module.json").try_exists()? {
            Self::read(dir)
        } else {
            Self::parse(include_bytes!("../../module.json"))
        }
    }
    pub fn files(&self, companions: &[String]) -> Result<Vec<String>> {
        let mut names = vec![
            filename(&self.executable),
            "module.json".into(),
            "LICENSE".into(),
        ];
        for name in companions {
            ensure!(
                name.starts_with(|c: char| c.is_ascii_lowercase())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "invalid binary name"
            );
            let f = filename(name);
            ensure!(!names.contains(&f), "duplicate artifact");
            names.push(f);
        }
        Ok(names)
    }
}
