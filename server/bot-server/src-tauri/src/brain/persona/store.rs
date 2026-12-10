//! Runtime persona loader: validates a persona directory, falls back to the next
//! source on failure, and keeps the last good snapshot when a reload is invalid.
use super::{EXAMPLES_MD, HUMOR_MD, IDENTITY_MD, MANIFEST_JSON, NAMES_MD, SAFETY_MD, SELF_MD, SPEECH_MD, STYLE_MD};
use crate::brain::emotion::OFFERED;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

const MAX_BLOCK_BYTES: usize = 8 * 1024;
const MAX_PATH_BYTES: usize = 24 * 1024;
const REQUIRED_BLOCKS: [&str; 3] = ["identity", "style", "safety"];
const HARSH_WORDS: [&str; 6] = ["笨死", "傻", "蠢", "废物", "闭嘴", "滚"];
const RESERVED_MARK: &str = "〔转交〕";
const MANIFEST_FILE: &str = "persona.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonaSource { Env, Override, Bundled, CompiledIn }

impl PersonaSource {
    pub fn label_zh(self) -> &'static str {
        match self { Self::Env => "测试目录", Self::Override => "自定义", Self::Bundled => "内置", Self::CompiledIn => "内置(编译)" }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonaIssue {
    pub code: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

impl PersonaIssue {
    fn new(code: &str, file: Option<&str>, message: impl Into<String>) -> Self {
        Self { code: code.into(), file: file.map(str::to_owned), line: None, column: None, message: message.into() }
    }
    fn at(mut self, line: usize, column: usize) -> Self { self.line = Some(line); self.column = Some(column); self }
}

#[derive(Debug, Clone, Serialize)]
pub struct PersonaBlock { pub id: String, pub title: String, pub file: String, pub text: String, pub sha256: String }

#[derive(Debug, Clone, Serialize)]
pub struct PersonaSnapshot {
    pub version: String,
    pub hash: String,
    pub source: PersonaSource,
    pub dir: Option<PathBuf>,
    pub blocks: Vec<PersonaBlock>,
    pub core: String,
    pub harness: String,
    pub scene: String,
    pub loaded_at_ms: u64,
    pub warnings: Vec<PersonaIssue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestBlock { id: String, file: String, title: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestPaths { core: Vec<String>, harness: Vec<String>, scene: Vec<String> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest { schema: u32, version: String, blocks: Vec<ManifestBlock>, paths: ManifestPaths }

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// Removes `<!-- -->` comments; an unterminated comment runs to the end of the text.
fn strip_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") { Some(end) => rest = &rest[start + end + 3..], None => return out }
    }
    out.push_str(rest);
    out
}

/// Blanks comment text but keeps newlines, so line numbers match the raw file.
fn mask_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_comment = false;
    let mut i = 0;
    while i < raw.len() {
        let rest = &raw[i..];
        if !in_comment && rest.starts_with("<!--") { in_comment = true; }
        let closes = in_comment && rest.starts_with("-->");
        let width = if closes { 3 } else { rest.chars().next().map_or(1, char::len_utf8) };
        for c in rest[..width].chars() { out.push(if in_comment && c != '\n' { ' ' } else { c }); }
        if closes { in_comment = false; }
        i += width;
    }
    out
}

/// `〔id〕` tags whose id follows the rule in brain/emotion.rs (1–15 of `a-z`, `_`, `-`): (id, 1-based line, column).
fn ascii_tags(masked: &str) -> Vec<(&str, usize, usize)> {
    let mut found = Vec::new();
    for (index, line) in masked.lines().enumerate() {
        let mut from = 0;
        while let Some(open) = line[from..].find('〔') {
            let body = from + open + '〔'.len_utf8();
            let Some(close) = line[body..].find('〕') else { break };
            let id = &line[body..body + close];
            if (1..=15).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_lowercase() || c == b'_' || c == b'-') {
                found.push((id, index + 1, line[..from + open].chars().count() + 1));
            }
            from = body + close + '〕'.len_utf8();
        }
    }
    found
}

fn check_block(id: &str, file: &str, raw: &str, text: &str, warnings: &mut Vec<PersonaIssue>) -> Vec<PersonaIssue> {
    let mut errors = Vec::new();
    if text.is_empty() {
        errors.push(PersonaIssue::new("persona_block_empty", Some(file), format!("{file} 里没有内容")));
    }
    if text.len() > MAX_BLOCK_BYTES {
        errors.push(PersonaIssue::new("persona_too_large", Some(file), format!("{file} 超过 {} KB", MAX_BLOCK_BYTES / 1024)));
    }
    let masked = mask_comments(raw);
    for (tag, line, column) in ascii_tags(&masked) {
        if !OFFERED.contains(&tag) {
            errors.push(PersonaIssue::new("persona_tag_not_offered", Some(file), format!("表情标签〔{tag}〕不在允许的表情列表里")).at(line, column));
        }
    }
    if id == "examples" {
        for (index, line) in masked.lines().enumerate() {
            let line = line.trim_start();
            if !line.starts_with("小呆：") { continue; }
            if let Some(at) = line.find(RESERVED_MARK) {
                errors.push(PersonaIssue::new("persona_reserved_mark", Some(file), "示范里小呆的回答不能出现〔转交〕，这是系统保留的转交标记")
                    .at(index + 1, line[..at].chars().count() + 1));
            }
            if let Some(word) = HARSH_WORDS.iter().find(|w| line.contains(**w)) {
                warnings.push(PersonaIssue::new("persona_tone_warning", Some(file), format!("示范里小呆的回答带有「{word}」，语气可能偏重")).at(index + 1, 1));
            }
        }
    }
    errors
}

/// Reads one block file strictly inside `dir` (no separators, no `..`, no symlink escape).
fn read_in_dir(dir: &Path, file: &str) -> Result<String, PersonaIssue> {
    if file.is_empty() || file.contains(['/', '\\']) || file.contains("..") || Path::new(file).is_absolute() {
        return Err(PersonaIssue::new("persona_file_outside", Some(file), format!("文件名「{file}」必须是人设目录里的直接文件")));
    }
    let missing = || PersonaIssue::new("persona_file_missing", Some(file), format!("找不到文件 {file}，或它不是 UTF-8 文本"));
    let root = dir.canonicalize().map_err(|_| missing())?;
    let path = root.join(file).canonicalize().map_err(|_| missing())?;
    if path.parent() != Some(root.as_path()) {
        return Err(PersonaIssue::new("persona_file_outside", Some(file), format!("文件「{file}」指向人设目录之外")));
    }
    if !path.is_file() { return Err(missing()); }
    std::fs::read_to_string(&path).map_err(|_| missing())
}

fn build(manifest_json: &str, source: PersonaSource, dir: Option<PathBuf>,
         read: &dyn Fn(&str) -> Result<String, PersonaIssue>) -> Result<PersonaSnapshot, Vec<PersonaIssue>> {
    let manifest: Manifest = serde_json::from_str(manifest_json).map_err(|e| {
        vec![PersonaIssue::new("persona_manifest_invalid", Some(MANIFEST_FILE), format!("persona.json 格式不对：{e}")).at(e.line(), e.column())]
    })?;
    let mut errors = Vec::new();
    let invalid = |message: String| PersonaIssue::new("persona_manifest_invalid", Some(MANIFEST_FILE), message);
    if manifest.schema != 1 { errors.push(invalid(format!("schema 必须是 1，现在是 {}", manifest.schema))); }
    let version = manifest.version.as_str();
    if version.is_empty() || version.len() > 64 || !version.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) {
        errors.push(PersonaIssue::new("persona_version_invalid", Some(MANIFEST_FILE), "version 只能含字母、数字、. _ -，且不超过 64 个字符"));
    }
    let mut ids = std::collections::HashSet::new();
    for block in &manifest.blocks {
        if !ids.insert(block.id.as_str()) { errors.push(invalid(format!("块 id「{}」重复", block.id))); }
    }
    let paths = [("core", &manifest.paths.core), ("harness", &manifest.paths.harness), ("scene", &manifest.paths.scene)];
    for (name, list) in paths {
        for id in list.iter().filter(|id| !ids.contains(id.as_str())) {
            errors.push(invalid(format!("路径 {name} 引用了不存在的块「{id}」")));
        }
        for required in REQUIRED_BLOCKS {
            if !ids.contains(required) || !list.iter().any(|id| id == required) {
                errors.push(PersonaIssue::new("persona_block_missing", Some(MANIFEST_FILE), format!("路径 {name} 缺少必需的块「{required}」")));
            }
        }
    }

    let mut warnings = Vec::new();
    let mut blocks: Vec<PersonaBlock> = Vec::new();
    for block in &manifest.blocks {
        let raw = match read(&block.file) {
            Ok(raw) => raw,
            Err(issue) => { errors.push(issue); continue; }
        };
        let text = strip_comments(&raw).trim().to_owned();
        errors.extend(check_block(&block.id, &block.file, &raw, &text, &mut warnings));
        blocks.push(PersonaBlock { id: block.id.clone(), title: block.title.clone(), file: block.file.clone(),
            sha256: hex(&Sha256::digest(text.as_bytes())), text });
    }
    let mut assembled = Vec::new();
    for (name, list) in paths {
        let text = list.iter().filter_map(|id| blocks.iter().find(|b| &b.id == id)).map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        if text.len() > MAX_PATH_BYTES {
            errors.push(PersonaIssue::new("persona_too_large", Some(MANIFEST_FILE), format!("路径 {name} 合计超过 {} KB", MAX_PATH_BYTES / 1024)));
        }
        assembled.push(text);
    }
    if !errors.is_empty() { return Err(errors); }
    let all = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
    let [core, harness, scene]: [String; 3] = assembled.try_into().expect("three paths");
    Ok(PersonaSnapshot { version: manifest.version, hash: hex(&Sha256::digest(all.as_bytes()))[..12].to_owned(), source, dir, blocks,
        core, harness, scene, loaded_at_ms: crate::time::now_ms(), warnings })
}

/// Loads and validates a persona directory, collecting every error.
pub fn load_dir(dir: &Path, source: PersonaSource) -> Result<PersonaSnapshot, Vec<PersonaIssue>> {
    let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE)).map_err(|_| {
        vec![PersonaIssue::new("persona_manifest_invalid", Some(MANIFEST_FILE), "读不到 persona.json，或它不是 UTF-8 文本")]
    })?;
    build(&manifest, source, Some(dir.to_owned()), &|file| read_in_dir(dir, file))
}

/// Texts compiled into the binary, by file name.
fn compiled_files() -> [(&'static str, &'static str); 9] {
    [(MANIFEST_FILE, MANIFEST_JSON), ("identity.md", IDENTITY_MD), ("style.md", STYLE_MD), ("speech.md", SPEECH_MD),
     ("safety.md", SAFETY_MD), ("names.md", NAMES_MD), ("self.md", SELF_MD), ("humor.md", HUMOR_MD), ("examples.md", EXAMPLES_MD)]
}

pub fn compiled_in() -> PersonaSnapshot {
    build(MANIFEST_JSON, PersonaSource::CompiledIn, None, &|file| {
        compiled_files().iter().find(|(name, _)| *name == file).map(|(_, text)| (*text).to_owned())
            .ok_or_else(|| PersonaIssue::new("persona_file_missing", Some(file), format!("内置人设没有文件 {file}")))
    }).unwrap_or_else(|errors| panic!("compiled-in persona is invalid: {errors:?}"))
}

#[derive(Debug, Clone)]
pub struct PersonaDirs { pub env: Option<PathBuf>, pub override_dir: PathBuf, pub bundled: Option<PathBuf> }

impl PersonaDirs {
    pub fn from_env(config_dir: &Path, bundled: Option<PathBuf>) -> Self {
        let env = std::env::var_os("XIAODAI_PERSONA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
        Self { env, override_dir: config_dir.join("persona").join("xiaodai"), bundled }
    }

    /// Candidate directories in precedence order; only those holding persona.json count.
    fn candidates(&self) -> Vec<(PersonaSource, PathBuf)> {
        [(PersonaSource::Env, self.env.clone()), (PersonaSource::Override, Some(self.override_dir.clone())), (PersonaSource::Bundled, self.bundled.clone())]
            .into_iter().filter_map(|(source, dir)| dir.map(|d| (source, d))).filter(|(_, d)| d.join(MANIFEST_FILE).is_file()).collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Fallback { pub from: PersonaSource, pub errors: Vec<PersonaIssue> }

#[derive(Debug)]
pub struct Reloaded { pub snapshot: Arc<PersonaSnapshot>, pub changed: bool }

#[derive(Debug)]
pub struct ReloadFailed { pub kept: Arc<PersonaSnapshot>, pub errors: Vec<PersonaIssue> }

pub struct PersonaStore {
    dirs: PersonaDirs,
    current: RwLock<Arc<PersonaSnapshot>>,
    last_error: Mutex<Option<Vec<PersonaIssue>>>,
}

impl PersonaStore {
    pub fn load(dirs: PersonaDirs) -> (Self, Vec<Fallback>) {
        let mut fallbacks = Vec::new();
        let mut chosen = None;
        for (source, dir) in dirs.candidates() {
            match load_dir(&dir, source) {
                Ok(snapshot) => { chosen = Some(snapshot); break; }
                Err(errors) => fallbacks.push(Fallback { from: source, errors }),
            }
        }
        let snapshot = chosen.unwrap_or_else(compiled_in);
        (Self { dirs, current: RwLock::new(Arc::new(snapshot)), last_error: Mutex::new(None) }, fallbacks)
    }

    pub fn snapshot(&self) -> Arc<PersonaSnapshot> {
        self.current.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn dirs(&self) -> &PersonaDirs { &self.dirs }

    pub fn last_error(&self) -> Option<Vec<PersonaIssue>> { self.last_error.lock().unwrap_or_else(|e| e.into_inner()).clone() }

    fn set_last_error(&self, value: Option<Vec<PersonaIssue>>) { *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = value; }

    /// Re-reads the highest-precedence source; an invalid result leaves the current snapshot untouched.
    pub fn reload(&self) -> Result<Reloaded, ReloadFailed> {
        let next = match self.dirs.candidates().into_iter().next() {
            Some((source, dir)) => load_dir(&dir, source),
            None => Ok(compiled_in()),
        };
        let kept = self.snapshot();
        match next {
            Err(errors) => {
                self.set_last_error(Some(errors.clone()));
                Err(ReloadFailed { kept, errors })
            }
            Ok(snapshot) => {
                let changed = kept.hash != snapshot.hash || kept.version != snapshot.version || kept.source != snapshot.source;
                let snapshot = Arc::new(snapshot);
                *self.current.write().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&snapshot);
                self.set_last_error(None);
                Ok(Reloaded { snapshot, changed })
            }
        }
    }

    /// Copies the bundled set into the override directory so it can be edited. Does not reload.
    pub fn copy_bundled(&self) -> Result<PathBuf, String> {
        let target = &self.dirs.override_dir;
        if target.join(MANIFEST_FILE).exists() { return Err("persona_override_exists".into()); }
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        match self.dirs.bundled.as_ref().filter(|d| d.join(MANIFEST_FILE).is_file()) {
            Some(dir) => {
                for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if entry.path().is_file() && (name.ends_with(".md") || name == MANIFEST_FILE) {
                        files.push((name, std::fs::read(entry.path()).map_err(|e| e.to_string())?));
                    }
                }
            }
            None => files.extend(compiled_files().into_iter().map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()))),
        }
        for (name, bytes) in files { crate::brain::settings::private_write(&target.join(name), &bytes)?; }
        Ok(target.clone())
    }

    /// Moves the override aside (never deletes it) so the bundled persona applies on the next reload.
    pub fn use_bundled(&self) -> Result<Option<PathBuf>, String> {
        let dir = &self.dirs.override_dir;
        if !dir.exists() { return Ok(None); }
        let parent = dir.parent().ok_or("persona_override_parent_missing")?;
        let moved = parent.join(format!("xiaodai.disabled-{}", crate::time::now_ms()));
        std::fs::rename(dir, &moved).map_err(|e| e.to_string())?;
        Ok(Some(moved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::persona;

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let home = std::env::var("HOME").expect("HOME");
            let dir = Path::new(&home).join("Xiaodai_Server/runtime/tmp/persona-tests").join(uuid::Uuid::new_v4().to_string());
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        /// A subdirectory holding the full compiled-in persona set.
        fn set(&self, name: &str) -> PathBuf {
            let dir = self.0.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in compiled_files() { std::fs::write(dir.join(file), text).unwrap(); }
            dir
        }
    }
    impl Drop for TestDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn codes(errors: &[PersonaIssue]) -> Vec<&str> { errors.iter().map(|e| e.code.as_str()).collect() }
    fn dirs(t: &TestDir, bundled: Option<PathBuf>) -> PersonaDirs {
        PersonaDirs { env: None, override_dir: t.0.join("config/persona/xiaodai"), bundled }
    }
    fn edit(dir: &Path, file: &str, text: &str) { std::fs::write(dir.join(file), text).unwrap(); }

    #[test]
    fn compiled_in_matches_persona_functions() {
        let snapshot = compiled_in();
        assert_eq!((snapshot.core.as_str(), snapshot.harness.as_str(), snapshot.scene.as_str()),
            (persona::core().as_str(), persona::harness().as_str(), persona::scene().as_str()));
        assert_eq!(snapshot.source, PersonaSource::CompiledIn);
        assert_eq!(snapshot.hash.len(), 12);
    }

    #[test]
    fn repo_bundled_dir_validates_and_equals_compiled_in() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../persona/xiaodai");
        let loaded = load_dir(&dir, PersonaSource::Bundled).unwrap_or_else(|e| panic!("{e:?}"));
        let compiled = compiled_in();
        assert_eq!((loaded.core, loaded.harness, loaded.scene), (compiled.core, compiled.harness, compiled.scene));
        assert_eq!(loaded.hash, compiled.hash);
    }

    #[test]
    fn valid_override_wins_over_bundled() {
        let t = TestDir::new();
        let bundled = t.set("bundled");
        let d = dirs(&t, Some(bundled));
        let over = t.set("config/persona/xiaodai");
        edit(&over, "identity.md", "我是小呆，一个自定义的家人。");
        let (store, fallbacks) = PersonaStore::load(d);
        assert!(fallbacks.is_empty());
        assert_eq!(store.snapshot().source, PersonaSource::Override);
        assert!(store.snapshot().core.contains("自定义的家人"));
    }

    #[test]
    fn invalid_override_at_startup_falls_back_to_bundled() {
        let t = TestDir::new();
        let bundled = t.set("bundled");
        let over = t.set("config/persona/xiaodai");
        edit(&over, "style.md", "");
        let (store, fallbacks) = PersonaStore::load(dirs(&t, Some(bundled)));
        assert_eq!(store.snapshot().source, PersonaSource::Bundled);
        assert_eq!(fallbacks.len(), 1);
        assert_eq!(fallbacks[0].from, PersonaSource::Override);
        assert_eq!(codes(&fallbacks[0].errors), ["persona_block_empty"]);
    }

    #[test]
    fn invalid_reload_keeps_snapshot_and_sets_last_error() {
        let t = TestDir::new();
        let over = t.set("config/persona/xiaodai");
        let (store, _) = PersonaStore::load(dirs(&t, None));
        let before = store.snapshot();
        edit(&over, "safety.md", "〔grumpy〕不行。");
        let failed = store.reload().unwrap_err();
        assert_eq!(failed.kept.hash, before.hash);
        assert_eq!(store.snapshot().hash, before.hash);
        assert_eq!(codes(&store.last_error().unwrap()), ["persona_tag_not_offered"]);
        edit(&over, "safety.md", "安全第一。");
        let ok = store.reload().unwrap();
        assert!(ok.changed);
        assert!(store.last_error().is_none());
    }

    #[test]
    fn unchanged_reload_is_not_changed() {
        let t = TestDir::new();
        t.set("config/persona/xiaodai");
        let (store, _) = PersonaStore::load(dirs(&t, None));
        assert!(!store.reload().unwrap().changed);
    }

    #[test]
    fn missing_file_empty_and_oversized_blocks_are_reported() {
        let t = TestDir::new();
        let dir = t.set("p");
        std::fs::remove_file(dir.join("names.md")).unwrap();
        edit(&dir, "style.md", "<!-- only a comment -->\n  \n");
        edit(&dir, "speech.md", &"字".repeat(3000));
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        let mut found = codes(&errors);
        found.sort();
        assert_eq!(found, ["persona_block_empty", "persona_file_missing", "persona_too_large"]);
    }

    #[test]
    fn assembled_path_over_limit_is_reported() {
        let t = TestDir::new();
        let dir = t.set("p");
        for file in ["identity.md", "style.md", "safety.md", "names.md"] { edit(&dir, file, &"a".repeat(7000)); }
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        assert!(errors.iter().any(|e| e.code == "persona_too_large" && e.file.as_deref() == Some("persona.json")));
    }

    #[test]
    fn unknown_tag_reports_file_and_line_but_comments_are_ignored() {
        let t = TestDir::new();
        let dir = t.set("p");
        edit(&dir, "style.md", "第一行\n<!-- 〔nope〕 -->\n〔转交〕和〔happy〕可以\n第四行〔smirk〕在这里\n");
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!((errors[0].code.as_str(), errors[0].file.as_deref(), errors[0].line), ("persona_tag_not_offered", Some("style.md"), Some(4)));
        assert!(errors[0].message.contains("〔smirk〕"));
    }

    #[test]
    fn reserved_mark_in_example_reply_is_an_error() {
        let t = TestDir::new();
        let dir = t.set("p");
        edit(&dir, "examples.md", "用户：帮我查\n小呆：〔happy〕好的〔转交〕\n");
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        assert_eq!((codes(&errors), errors[0].line), (vec!["persona_reserved_mark"], Some(2)));
    }

    #[test]
    fn harsh_example_is_only_a_warning() {
        let t = TestDir::new();
        let dir = t.set("p");
        edit(&dir, "examples.md", "用户：我错了\n小呆：〔happy〕你真笨死了。\n");
        let snapshot = load_dir(&dir, PersonaSource::Override).unwrap();
        assert_eq!(codes(&snapshot.warnings), ["persona_tone_warning"]);
    }

    #[test]
    fn comments_are_stripped_from_text() {
        let t = TestDir::new();
        let dir = t.set("p");
        edit(&dir, "style.md", "说话短一点。<!-- 备注\n多行 -->\n");
        let snapshot = load_dir(&dir, PersonaSource::Override).unwrap();
        assert_eq!(snapshot.blocks.iter().find(|b| b.id == "style").unwrap().text, "说话短一点。");
    }

    #[test]
    fn manifest_problems_are_collected() {
        let t = TestDir::new();
        let dir = t.set("p");
        let manifest = r#"{"schema":2,"version":"bad version","blocks":[{"id":"identity","file":"identity.md","title":"a"},
            {"id":"identity","file":"style.md","title":"b"}],"paths":{"core":["identity","ghost"],"harness":[],"scene":[]}}"#;
        edit(&dir, "persona.json", manifest);
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        let found = codes(&errors);
        for code in ["persona_manifest_invalid", "persona_version_invalid", "persona_block_missing"] { assert!(found.contains(&code), "{code}"); }
        edit(&dir, "persona.json", r#"{"schema":1,"version":"v","blocks":[],"paths":{"core":[],"harness":[],"scene":[]},"extra":1}"#);
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        assert_eq!(errors[0].code, "persona_manifest_invalid");
        assert!(errors[0].line.is_some());
    }

    #[test]
    fn path_traversal_in_file_is_rejected() {
        let t = TestDir::new();
        let dir = t.set("p");
        edit(&t.0, "x.md", "外面的文件");
        let manifest = MANIFEST_JSON.replace("\"style.md\"", "\"../x.md\"");
        edit(&dir, "persona.json", &manifest);
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        assert_eq!(codes(&errors), ["persona_file_outside"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escaping_the_dir_is_rejected() {
        let t = TestDir::new();
        let dir = t.set("p");
        edit(&t.0, "outside.md", "外面的文件");
        std::fs::remove_file(dir.join("style.md")).unwrap();
        std::os::unix::fs::symlink(t.0.join("outside.md"), dir.join("style.md")).unwrap();
        let errors = load_dir(&dir, PersonaSource::Override).unwrap_err();
        assert_eq!(codes(&errors), ["persona_file_outside"]);
    }

    #[test]
    fn copy_bundled_refuses_existing_override_and_use_bundled_renames() {
        let t = TestDir::new();
        let (store, _) = PersonaStore::load(dirs(&t, None));
        let target = store.copy_bundled().unwrap();
        assert_eq!(load_dir(&target, PersonaSource::Override).unwrap().hash, compiled_in().hash);
        assert_eq!(store.copy_bundled().unwrap_err(), "persona_override_exists");
        let moved = store.use_bundled().unwrap().unwrap();
        assert!(!target.exists() && moved.join("persona.json").is_file());
        assert!(store.use_bundled().unwrap().is_none());
    }

    #[test]
    fn copy_bundled_uses_the_bundled_dir_when_present() {
        let t = TestDir::new();
        let bundled = t.set("bundled");
        edit(&bundled, "identity.md", "我是小呆，来自内置目录。");
        let (store, _) = PersonaStore::load(dirs(&t, Some(bundled)));
        let target = store.copy_bundled().unwrap();
        assert!(std::fs::read_to_string(target.join("identity.md")).unwrap().contains("内置目录"));
    }

    #[test]
    fn scene_prompt_embeds_exactly_the_given_persona() {
        let prompt = crate::brain::scene::system_prompt("PERSONA-SENTINEL-主人设", "zh", "ctx");
        assert!(prompt.contains("PERSONA-SENTINEL-主人设"));
        assert!(!prompt.contains(persona::scene().as_str()));
    }

    #[test]
    fn in_flight_turn_keeps_its_snapshot_across_reload() {
        let t = TestDir::new();
        let over = t.set("config/persona/xiaodai");
        let (store, _) = PersonaStore::load(dirs(&t, None));
        let turn_a = store.snapshot();
        edit(&over, "identity.md", "我是小呆，改过之后的新身份。");
        store.reload().unwrap_or_else(|_| panic!("reload"));
        let turn_b = store.snapshot();
        let old = crate::brain::scene::system_prompt(&turn_a.scene, "zh", "ctx");
        let new = crate::brain::scene::system_prompt(&turn_b.scene, "zh", "ctx");
        assert!(!old.contains("改过之后的新身份"));
        assert!(new.contains("改过之后的新身份"));
        assert_ne!(turn_a.hash, turn_b.hash);
    }
}
