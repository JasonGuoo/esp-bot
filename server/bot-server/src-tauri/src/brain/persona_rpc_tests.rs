use super::*;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let home = std::env::var("HOME").expect("HOME");
        let dir = std::path::Path::new(&home).join("Xiaodai_Server/runtime/tmp/persona-tests").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn host(dir: &TempDir) -> Arc<BrainHost> { BrainHost::new(dir.0.clone(), None, Arc::new(|_| {}), None, None) }

#[tokio::test]
async fn get_returns_default_version_and_three_prompts() {
    let dir = TempDir::new();
    let host = host(&dir);
    let got = host.dispatch("persona.get", json!({})).await.unwrap();
    assert!(got["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(!got["blocks"].as_array().unwrap().is_empty());
    for key in ["core", "harness", "scene"] {
        assert!(got["assembled"][key].as_str().is_some_and(|t| !t.is_empty()), "{key}");
    }
}

#[tokio::test]
async fn invalid_edit_keeps_snapshot_and_valid_edit_applies() {
    let dir = TempDir::new();
    let host = host(&dir);
    let before = host.dispatch("persona.get", json!({})).await.unwrap();
    let copied = host.dispatch("persona.copy_bundled", json!({})).await.unwrap();
    assert_eq!(copied["ok"], true);
    let override_dir = PathBuf::from(copied["dir"].as_str().unwrap());
    let file = before["blocks"][0]["file"].as_str().unwrap().to_owned();
    let path = override_dir.join(&file);
    let original = std::fs::read_to_string(&path).unwrap();

    std::fs::write(&path, format!("{original}\n示范：〔smirk〕\n")).unwrap();
    let failed = host.dispatch("persona.reload", json!({})).await.unwrap();
    assert_eq!(failed["ok"], false);
    assert_eq!(failed["errors"][0]["file"], file);
    assert!(failed["errors"][0]["line"].as_u64().is_some());
    assert_eq!(failed["kept"]["hash"], before["hash"]);
    let after = host.dispatch("persona.get", json!({})).await.unwrap();
    assert_eq!(after["hash"], before["hash"]);
    assert!(after["last_error"].is_array());

    std::fs::write(&path, format!("{original}\n自定义测试句子。\n")).unwrap();
    let ok = host.dispatch("persona.reload", json!({})).await.unwrap();
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["changed"], true);
    let got = host.dispatch("persona.get", json!({})).await.unwrap();
    assert!(got["blocks"].to_string().contains("自定义测试句子"));
    assert!(got["last_error"].is_null());
}

#[tokio::test]
async fn use_bundled_moves_override_aside_and_reloads_default() {
    let dir = TempDir::new();
    let host = host(&dir);
    let default_hash = host.dispatch("persona.get", json!({})).await.unwrap()["hash"].clone();
    let copied = host.dispatch("persona.copy_bundled", json!({})).await.unwrap();
    let override_dir = PathBuf::from(copied["dir"].as_str().unwrap());
    let file = std::fs::read_dir(&override_dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "md")).unwrap();
    std::fs::write(&file, format!("{}\n另一句。\n", std::fs::read_to_string(&file).unwrap())).unwrap();
    assert_eq!(host.dispatch("persona.reload", json!({})).await.unwrap()["changed"], true);

    let used = host.dispatch("persona.use_bundled", json!({})).await.unwrap();
    assert_eq!(used["ok"], true);
    let moved = PathBuf::from(used["moved_to"].as_str().unwrap());
    assert!(moved.exists() && !override_dir.exists());
    assert_eq!(used["reload"]["ok"], true);
    assert_eq!(host.dispatch("persona.get", json!({})).await.unwrap()["hash"], default_hash);
}
