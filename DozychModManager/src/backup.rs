use crate::{
    installer::{atomic, lock},
    manifest::{check, digest},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
fn folder(home: &Path, index: &Path) -> io::Result<PathBuf> {
    Ok(home
        .join("backups")
        .join(digest(index.canonicalize()?.as_os_str().as_encoded_bytes())))
}
fn copies(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = fs::read_dir(root)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.retain(|p| p.extension().is_some_and(|s| s == "dat"));
    files.sort();
    Ok(files)
}
pub(crate) fn save(home: &Path, index: &Path, expected: &str) -> io::Result<()> {
    let root = folder(home, index)?;
    fs::create_dir_all(&root)?;
    let bytes = fs::read(index)?;
    check(digest(&bytes) == expected)?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    atomic(
        &root.join(format!("{time:032}-{expected}.dat")),
        &bytes,
        false,
    )?;
    let files = copies(&root)?;
    for p in files.iter().take(files.len().saturating_sub(10)) {
        fs::remove_file(p)?;
    }
    Ok(())
}
pub fn restore(home: &Path, index: &Path) -> io::Result<()> {
    let _guard = lock(home)?;
    let p = copies(&folder(home, index)?)?
        .pop()
        .ok_or_else(|| io::Error::other("Нет копий"))?;
    let data = fs::read(&p)?;
    check(
        p.file_stem()
            .unwrap()
            .to_string_lossy()
            .ends_with(&digest(&data)),
    )?;
    atomic(index, &data, true)?;
    let mods = home.join("mods");
    if mods.try_exists()? {
        for item in fs::read_dir(mods)? {
            let dir = item?.path();
            let journal = dir.join("backup.json");
            if journal.try_exists()? {
                let value: serde_json::Value = serde_json::from_slice(&fs::read(journal)?)?;
                if value["client"] == serde_json::json!(index.canonicalize()?) {
                    crate::installer::undo(index, &dir)?;
                }
            }
        }
    }
    Ok(())
}
#[test]
fn rotation() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let h = d.path();
    let i = h.join("index");
    for n in 0..12 {
        fs::write(&i, [n])?;
        save(h, &i, &digest(&[n]))?;
    }
    assert_eq!(copies(&folder(h, &i)?)?.len(), 10);
    fs::write(&i, b"bad")?;
    restore(h, &i)?;
    assert_eq!(fs::read(i)?, [11]);
    Ok(())
}
