//! Append-only project conversation shared by the desktop and MCP.
//! Earlier MCP documents were arrays, Studio used a versioned object.
use crate::{storage, ChatHistoryTurn};
use serde_json::{json, Value};
use std::path::Path;

fn load(path: &Path) -> Result<(Value, Vec<ChatHistoryTurn>), String> {
    let mut doc: Value = match std::fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("Cannot parse chat history: {e}"))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!([]),
        Err(e) => return Err(format!("Cannot open chat history: {e}")),
    };
    if doc.is_array() {
        doc = json!({"schema_version":"2.4","turns":doc});
    }
    if doc["schema_version"].as_str() != Some("2.4") {
        return Err("Unknown project chat format".into());
    }
    let turns: Vec<ChatHistoryTurn> = serde_json::from_value(doc["turns"].clone())
        .map_err(|e| format!("Invalid chat records: {e}"))?;
    if !turns.windows(2).all(|w| w[0].turn_id < w[1].turn_id) {
        return Err("Invalid chat sequence".into());
    }
    Ok((doc, turns))
}

pub fn read(project: &Path) -> Result<Vec<ChatHistoryTurn>, String> {
    let path = storage::checked_child(project, Path::new("chat_history.json"))?;
    load(&path).map(|(_, turns)| turns)
}

pub fn append(project: &Path, local: &[ChatHistoryTurn]) -> Result<Vec<ChatHistoryTurn>, String> {
    let _lock = storage::lock_project(project)?;
    if !storage::checked_child(project, Path::new("project.json"))?.is_file() {
        return Err("Missing project manifest".into());
    }
    let path = storage::checked_child(project, Path::new("chat_history.json"))?;
    let (mut doc, mut turns) = load(&path)?;
    let items = doc["turns"]
        .as_array_mut()
        .ok_or("Expected project chat list")?;
    for mut turn in local.iter().cloned() {
        turn.turn_id = turns
            .last()
            .map_or(0, |t| t.turn_id)
            .checked_add(1)
            .ok_or("Chat id overflow")?;
        items.push(serde_json::to_value(&turn).map_err(|e| e.to_string())?);
        turns.push(turn);
    }
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    storage::atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(turns)
}

#[test]
fn upgrades_old_arrays_preserves_metadata_and_rejects_unclear_records() {
    use std::fs;
    let root = std::env::temp_dir().join(format!(
        "chat-{}-{:?}.solidproj",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("project.json"), b"{}").unwrap();
    let path = root.join("chat_history.json");
    let mut turn = ChatHistoryTurn {
        turn_id: 8,
        role: "system".into(),
        timestamp_unix: 2,
        content: "header".into(),
    };
    let mut old = json!([turn]);
    old[0]["note"] = json!("retain");
    fs::write(&path, old.to_string()).unwrap();
    turn.role = "user".into();
    let all = append(&root, &[turn]).unwrap();
    assert_eq!(all[0].turn_id, 8);
    assert_eq!(all[1].turn_id, 9);
    let record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(record["turns"][0]["note"], "retain");
    assert_eq!(read(&root).unwrap().len(), 2);
    for bad in ["{}", "[broken", r#"{"schema_version":"4","turns":[]}"#] {
        fs::write(&path, bad).unwrap();
        assert!(append(&root, &all).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    }
    fs::remove_dir_all(root).unwrap();
}
