use super::*;

#[test]
fn old_output_folder_moves_on_only_when_empty() {
    let d = tempfile::tempdir().unwrap();
    let (old, new) = (d.path().join(engine::LEGACY), d.path().join("GhostTools"));
    let saved = |folder: &Path| Prefs { folder: folder.into(), ..Default::default() };
    fs::create_dir(&old).unwrap();
    let mut p = saved(&old);
    assert!(rebrand(&mut p, d.path()));
    assert!(p.folder == new && new.is_dir() && old.is_dir());
    assert!(!rebrand(&mut p, d.path()));
    // A folder with files, or one the user chose, stays.
    fs::write(old.join("clip.mp4"), b"x").unwrap();
    for folder in [old.clone(), d.path().join("Mine")] {
        let mut p = saved(&folder);
        assert!(!rebrand(&mut p, d.path()));
        assert_eq!(p.folder, folder);
    }
}
#[test]
fn old_settings_keep_their_values() {
    let mut p = Prefs::default();
    p.record.exclude_ghosttools = false;
    let new = serde_json::to_string(&p).unwrap();
    assert!(new.contains("\"excludeGhosttools\":false"));
    let old = new.replace("excludeGhosttools", &format!("excludeQ{}", engine::LEGACY[1..].to_lowercase()));
    assert_ne!(old, new);
    let read: Prefs = serde_json::from_str(&current_keys(&old)).unwrap();
    assert!(!read.record.exclude_ghosttools);
}
