// Called under the same exclusive lock as install/disable. Never replay offsets
// from the old release. Build replacements against the current client instead.
use super::*;
use std::collections::HashSet;
use std::path::PathBuf;

pub fn reconcile(home: &Path, index: &Path) -> io::Result<usize> {
    let _guard = lock(home)?;
    let client = index.canonicalize()?;
    let root = client.parent().unwrap();
    let mut wanted = Vec::new();
    if !home.join("mods").try_exists()? {
        return Ok(0);
    }
    for entry in fs::read_dir(home.join("mods"))? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || !entry.file_name().to_string_lossy().starts_with("mod-")
        {
            continue;
        }
        let dir = entry.path();
        let journal = dir.join("backup.json");
        if !journal.try_exists()? {
            continue;
        }
        let c: Change = serde_json::from_slice(&fs::read(journal)?)?;
        if c.client == client {
            wanted.push((dir, c));
        }
    }
    if wanted.is_empty() {
        return Ok(0);
    }
    let before = digest(&fs::read(&client)?);
    let text = plain(&client)?;
    check(text.ends_with('!'))?;
    let map = CompositeMapperFile::open(&client)?;
    let mut changes = active(home, &client, &text)?;
    let mut updates: Vec<(PathBuf, Change)> = vec![];
    let mut missing = vec![];
    let mut groups = HashSet::new();
    let mut targets = HashSet::new();
    for (dir, old) in wanted {
        let m = library::load(&dir)?;
        let bytes = fs::read(dir.join("payload.gpk"))?;
        m.verify(&bytes)?;
        let stem = format!("DMM_{}", &digest(m.id.as_bytes())[..20]);
        let dest = root.join(format!("{stem}.gpk"));
        if dest.try_exists()? {
            m.verify(&fs::read(&dest)?)?;
        } else {
            missing.push((dest, bytes.clone()));
        }
        let e = map
            .get(&m.target_package)
            .ok_or_else(|| io::Error::other(format!("Нет цели для {}", m.name)))?;
        check(targets.insert(e.composite_name.clone()))?;
        let added = format!(
            "{stem}?{},{},0,{},|!",
            e.object_path,
            e.composite_name,
            bytes.len()
        );
        if e.filename == stem {
            check(old.added == added && text.split_inclusive('!').any(|s| s == added))?;
            continue;
        }
        check(
            !e.filename.starts_with("DMM_")
                && !text.contains(&format!("{stem}?"))
                && text.matches(&format!(",{},", e.composite_name)).count() == 1,
        )?;
        let prefix = format!("{}?", e.filename);
        let original = changes
            .iter()
            .map(|c| c.original.as_str())
            .find(|s| s.starts_with(&prefix))
            .or_else(|| text.split_inclusive('!').find(|s| s.starts_with(&prefix)))
            .ok_or_else(|| io::Error::other("Нет исходной группы"))?
            .to_owned();
        groups.insert(original.clone());
        updates.push((
            dir.join("backup.json"),
            Change {
                client: client.clone(),
                original,
                added,
                remaining: String::new(),
                before: before.clone(),
                after: String::new(),
            },
        ));
    }
    if updates.is_empty() && missing.is_empty() {
        return Ok(0);
    }
    let mut next = text;
    let mut from = vec![];
    for group in groups {
        from.push((block(&group, &changes)?, group));
    }
    let paths: Vec<_> = updates.iter().map(|(p, _)| p.clone()).collect();
    let first = changes.len();
    changes.extend(updates.into_iter().map(|(_, c)| c));
    for (old, group) in from {
        next = replace_block(&next, &old, &block(&group, &changes)?)?;
    }
    check(digest(&fs::read(&client)?) == before)?;
    if first == 0 && !paths.is_empty() {
        crate::backup::save(home, &client, &before)?;
    }
    let restored = missing.len();
    for (dest, data) in missing {
        atomic(&dest, &data, false)?;
    }
    if !paths.is_empty() {
        let after = digest(next.as_bytes());
        for (path, c) in paths.iter().zip(&mut changes[first..]) {
            c.after = after.clone();
            atomic(path, &serde_json::to_vec(c)?, true)?;
        }
        commit(&client, &next, &before)?;
        check(plain(&client)? == next)?;
    }
    Ok(paths.len().max(restored))
}

#[test]
fn patch_and_repair() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let h = d.path();
    let i = h.join("index.dat");
    encrypt_mapper(&i, b"A?X,X,0,2,|Y,Y,2,4,|!")?;
    let mut dirs = vec![];
    for (n, t) in ["X", "Y"].iter().enumerate() {
        let file = h.join(format!("{n}.gpk"));
        fs::write(&file, [193, 131, 42, 158, n as u8])?;
        let dir = library::import(h, &file, t)?;
        enable(&i, &dir)?;
        dirs.push(dir);
    }
    encrypt_mapper(&i, b"B?Z,Z,0,7,|X,X,7,4,|Y,Y,11,8,|!")?;
    let base = fs::read(&i)?;
    assert_eq!(reconcile(h, &i)?, 2);
    assert_eq!(reconcile(h, &i)?, 0);
    for dir in dirs {
        disable(&i, &dir)?;
    }
    assert_eq!(base, fs::read(&i)?);
    assert_eq!(reconcile(h, &i)?, 0);
    Ok(())
}
