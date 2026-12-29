use crate::{
    library,
    manifest::{check, digest},
    mapper::{CompositeMapperFile, decrypt_mapper, encrypt_mapper},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
#[derive(Serialize, Deserialize)]
struct Change {
    client: std::path::PathBuf,
    original: String,
    remaining: String,
    added: String,
    before: String,
    after: String,
}
pub(crate) fn atomic(path: &Path, data: &[u8], replace: bool) -> io::Result<()> {
    let mut t = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    t.write_all(data)?;
    t.as_file().sync_all()?;
    if replace {
        t.persist(path)?;
    } else {
        t.persist_noclobber(path)?;
    }
    Ok(())
}
pub(crate) fn lock(home: &Path) -> io::Result<fs::File> {
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("manager.lock"))?;
    f.try_lock().map_err(io::Error::other)?;
    Ok(f)
}
fn plain(index: &Path) -> io::Result<String> {
    String::from_utf8(decrypt_mapper(index)?).map_err(io::Error::other)
}
fn commit(index: &Path, text: &str, old: &str) -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new_in(index.parent().unwrap())?;
    encrypt_mapper(tmp.path(), text.as_bytes())?;
    tmp.as_file().sync_all()?;
    check(plain(tmp.path())? == text && digest(&fs::read(index)?) == old)?;
    tmp.persist(index)?;
    Ok(())
}
fn active(home: &Path, index: &Path, text: &str) -> io::Result<Vec<Change>> {
    let client = index.canonicalize()?;
    let mut list = Vec::new();
    let installed: std::collections::HashSet<_> = text
        .split_inclusive('!')
        .filter(|s| s.starts_with("DMM_"))
        .collect();
    for item in fs::read_dir(home.join("mods"))? {
        let path = item?.path().join("backup.json");
        if path.try_exists()? {
            let c: Change = serde_json::from_slice(&fs::read(path)?)?;
            if c.client == client && installed.contains(c.added.as_str()) {
                list.push(c);
            }
        }
    }
    Ok(list)
}
// Emit the unmodified records first, then the overrides in original record order.
fn block(original: &str, changes: &[Change]) -> io::Result<String> {
    let (name, records) = original
        .split_once('?')
        .ok_or_else(|| io::Error::other("Группа повреждена"))?;
    let mut keep = String::new();
    let mut overrides = String::new();
    let mut targets = std::collections::HashMap::new();
    for c in changes.iter().filter(|c| c.original == original) {
        let key = c
            .added
            .split(',')
            .nth(1)
            .ok_or_else(|| io::Error::other("Запись повреждена"))?;
        check(targets.insert(key, &c.added).is_none())?;
    }
    for record in records.trim_end_matches('!').split_inclusive('|') {
        let key = record
            .split(',')
            .nth(1)
            .ok_or_else(|| io::Error::other("Запись повреждена"))?;
        if let Some(s) = targets.remove(key) {
            overrides.push_str(s)
        } else {
            keep.push_str(record)
        }
    }
    check(targets.is_empty())?;
    if keep.is_empty() {
        Ok(overrides)
    } else {
        Ok(format!("{name}?{keep}!{overrides}"))
    }
}
fn replace_block(text: &str, from: &str, to: &str) -> io::Result<String> {
    let mut positions = text
        .match_indices(from)
        .filter(|(i, _)| *i == 0 || text.as_bytes()[i - 1] == b'!');
    let (i, _) = positions
        .next()
        .ok_or_else(|| io::Error::other("Группа изменена"))?;
    check(positions.next().is_none())?;
    Ok(format!("{}{to}{}", &text[..i], &text[i + from.len()..]))
}
pub fn enable(index: &Path, dir: &Path) -> io::Result<()> {
    let home = dir.parent().unwrap().parent().unwrap();
    let _guard = lock(home)?;
    enable_locked(index, dir, home)
}

// Staged in a separate library on the same volume. Keep the prior directory
// outside mods, including user previews, even if recovery itself fails.
pub fn compatible_target(id: &str, from: &str, to: &str) -> bool {
    from == to || (id == "BossEnrageDozych"
        && from == "ffe86d35_ae98a8a2_355e"
        && to == "c7a706fb_430a1c76_355f")
}
pub fn update(index: &Path, dir: &Path, staged: &Path, expected: &str) -> io::Result<()> {
    let home = dir.parent().and_then(Path::parent).ok_or_else(|| io::Error::other("Invalid mod path"))?;
    let _guard = lock(home)?;
    let old = library::load(dir)?;
    let new = library::load(staged)?;
    check(old.id == new.id && old.version == expected && compatible_target(&old.id, &old.target_package, &new.target_package))?;
    old.verify(&fs::read(dir.join("payload.gpk"))?)?;
    new.verify(&fs::read(staged.join("payload.gpk"))?)?;
    check(!staged.join("backup.json").try_exists()?)?;
    let backups = home.join("mod-backups");
    fs::create_dir_all(&backups)?;
    let saved = tempfile::tempdir_in(backups)?.keep().join(dir.file_name().unwrap());
    let active = dir.join("backup.json").try_exists()?;
    if active { undo(index, dir)?; }
    let mut moved = false;
    let mut swapped = false;
    let result = (|| -> io::Result<()> {
        fs::rename(dir, &saved)?;
        moved = true;
        fs::rename(staged, dir)?;
        swapped = true;
        enable_locked(index, dir, home)
    })();
    if let Err(err) = result {
        let restore = (|| -> io::Result<()> {
            if swapped {
                if dir.join("backup.json").try_exists()? { undo(index, dir)?; }
                fs::rename(dir, staged)?;
            }
            if moved { fs::rename(&saved, dir)?; }
            if active { enable_locked(index, dir, home)?; }
            Ok(())
        })();
        if let Err(e) = restore {
            return Err(io::Error::other(format!("Ошибка обновления: {err}. Ошибка отката: {e}. Копия: {}", saved.display())));
        }
        return Err(err);
    }
    Ok(())
}

fn enable_locked(index: &Path, dir: &Path, home: &Path) -> io::Result<()> {
    let m = library::load(dir)?;
    let bytes = fs::read(dir.join("payload.gpk"))?;
    m.verify(&bytes)?;
    let stem = format!("DMM_{}", digest(m.id.as_bytes()).get(..20).unwrap());
    let dest = index.parent().unwrap().join(format!("{stem}.gpk"));
    let journal = dir.join("backup.json");
    check(!dest.try_exists()? && !journal.try_exists()?)?;
    let before = digest(&fs::read(index)?);
    let map = CompositeMapperFile::open(index)?;
    let e = map
        .get(&m.target_package)
        .ok_or_else(|| io::Error::other("Цель не найдена"))?;
    let text = plain(index)?;
    let mut changes = active(home, index, &text)?;
    check(!e.filename.starts_with("DMM_"))?;
    let prefix = format!("{}?", e.filename);
    let original = changes
        .iter()
        .map(|c| c.original.as_str())
        .find(|s| s.starts_with(&prefix))
        .or_else(|| text.split_inclusive('!').find(|s| s.starts_with(&prefix)))
        .ok_or_else(|| io::Error::other("Нет исходной группы"))?
        .to_owned();
    let current = block(&original, &changes)?;
    let added = format!(
        "{stem}?{},{},0,{},|!",
        e.object_path,
        e.composite_name,
        bytes.len()
    );
    check(
        text.ends_with('!')
            && !text.contains(&format!("{stem}?"))
            && text.matches(&format!(",{},", e.composite_name)).count() == 1,
    )?;
    changes.push(Change {
        client: index.canonicalize()?,
        original: original.clone(),
        remaining: String::new(),
        added,
        before,
        after: String::new(),
    });
    let next = replace_block(&text, &current, &block(&original, &changes)?)?;
    let mut c = changes.pop().unwrap();
    c.after = digest(next.as_bytes());
    if changes.is_empty() {
        crate::backup::save(home, index, &c.before)?;
    }
    atomic(&journal, &serde_json::to_vec(&c)?, false)?;
    atomic(&dest, &bytes, false)?;
    commit(index, &next, &c.before)
}
pub use enable as install;
pub fn disable(index: &Path, dir: &Path) -> io::Result<()> {
    let _guard = lock(dir.parent().unwrap().parent().unwrap())?;
    undo(index, dir)
}
pub(crate) fn undo(index: &Path, dir: &Path) -> io::Result<()> {
    let journal = dir.join("backup.json");
    let c: Change = serde_json::from_slice(&fs::read(&journal)?)?;
    let m = library::load(dir)?;
    check(index.canonicalize()? == c.client)?;
    let dest = index
        .parent()
        .unwrap()
        .join(format!("DMM_{}.gpk", &digest(m.id.as_bytes())[..20]));
    let old = digest(&fs::read(index)?);
    let text = plain(index)?;
    let mut changes = active(dir.parent().unwrap().parent().unwrap(), index, &text)?;
    if text.contains(&c.added) {
        let current = block(&c.original, &changes)?;
        changes.retain(|other| other.added != c.added);
        let restored = replace_block(&text, &current, &block(&c.original, &changes)?)?;
        commit(index, &restored, &old)?;
    } else {
        check(!text.contains(&format!("DMM_{}?", &digest(m.id.as_bytes())[..20])))?;
    }
    if dest.try_exists()? {
        m.verify(&fs::read(&dest)?)?;
        fs::remove_file(dest)?;
    }
    fs::remove_file(journal)
}
pub fn remove(index: &Path, dir: &Path) -> io::Result<()> {
    let _guard = lock(dir.parent().unwrap().parent().unwrap())?;
    library::load(dir)?;
    if dir.join("backup.json").try_exists()? {
        undo(index, dir)?;
    }
    for name in [
        "payload.gpk",
        "preview.png",
        "screenshot1.png",
        "screenshot2.png",
        "screenshot3.png",
        "screenshot4.png",
        "screenshot5.png",
        "manifest.json",
    ] {
        let p = dir.join(name);
        if p.try_exists()? {
            fs::remove_file(p)?;
        }
    }
    fs::remove_dir(dir)
}
#[test]
fn lifecycle() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let home = d.path();
    let index = home.join("index.dat");
    let fixture = Path::new("tests/fixtures/CompositePackageMapper.dat");
    let (base, target) = if fixture.exists() {
        fs::copy(fixture, &index)?;
        (fs::read(&index)?, "c7a706fb_73c25aca_1d924")
    } else {
        encrypt_mapper(&index, b"A?X,X,1,2,|Y,Y,3,4,|!")?;
        (fs::read(&index)?, "X")
    };
    let path = home.join("Мод.gpk");
    fs::write(&path, [193, 131, 42, 158, 1])?;
    let dir = library::import(home, &path, target)?;
    enable(&index, &dir)?;
    assert_eq!(
        CompositeMapperFile::open(&index)?.get(target).unwrap().size,
        5
    );
    disable(&index, &dir)?;
    assert_eq!(base, fs::read(&index)?);
    enable(&index, &dir)?;
    remove(&index, &dir)?;
    assert_eq!(base, fs::read(index)?);
    Ok(())
}

#[test]
fn independent_mods() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let h = d.path();
    let index = h.join("index");
    encrypt_mapper(&index, b"A?X,X,0,2,|Y,Y,2,4,|!B?Z,Z,0,9,|!")?;
    let base = fs::read(&index)?;
    let mut dirs = vec![];
    for (n, t) in ["Y", "X", "Z", "X"].iter().enumerate() {
        let p = h.join("a.gpk");
        fs::write(&p, [193, 131, 42, 158, n as u8])?;
        let dir = library::import(h, &p, t)?;
        if n == 3 {
            assert!(enable(&index, &dir).is_err());
            break;
        }
        enable(&index, &dir)?;
        dirs.push(dir);
    }
    disable(&index, &dirs[0])?;
    let m = CompositeMapperFile::open(&index)?;
    assert_eq!(m.get("Y").unwrap().filename, "A");
    for t in ["X", "Z"] {
        assert!(m.get(t).unwrap().filename.starts_with("DMM_"));
    }
    enable(&index, &dirs[0])?;
    crate::backup::restore(h, &index)?;
    assert_eq!(fs::read(&index)?, base);
    for dir in &dirs {
        enable(&index, dir)?;
    }
    for i in [1, 2, 0] {
        remove(&index, &dirs[i])?;
    }
    assert_eq!(fs::read(index)?, base);
    Ok(())
}

#[test]
fn update_active_mod() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let home = d.path();
    let index = home.join("index");
    encrypt_mapper(&index, b"A?X,X,1,2,|Y,Y,3,4,|!")?;
    let original = fs::read(&index)?;
    let file = home.join("test.gpk");
    fs::write(&file, [193,131,42,158,1])?;
    let dir = library::import(home, &file, "X")?;
    enable(&index, &dir)?;
    let staged = library::import(&home.join("staging"), &file, "X")?;
    let mut m = library::load(&staged)?;
    m.version = "2".into();
    let data = [193,131,42,158,2,3];
    m.files[0].sha256 = digest(&data);
    fs::write(staged.join("manifest.json"), serde_json::to_vec(&m)?)?;
    assert!(update(&index,&dir,&staged,"1").is_err());
    assert!(dir.join("backup.json").exists());
    fs::write(staged.join("payload.gpk"), data)?;
    update(&index,&dir,&staged,"1")?;
    assert_eq!(library::load(&dir)?.version,"2");
    assert_eq!(CompositeMapperFile::open(&index)?.get("X").unwrap().size,6);
    disable(&index,&dir)?;
    assert_eq!(original, fs::read(index)?);
    Ok(())
}

#[test]
fn migrate_boss_texture_to_movie() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let home = d.path();
    let index = home.join("index");
    let old = "ffe86d35_ae98a8a2_355e";
    let new = "c7a706fb_430a1c76_355f";
    assert!(!compatible_target("Other", old, new));
    assert!(!compatible_target("BossEnrageDozych", new, old));
    let fixture = format!("Tex?{old}.GageBoss_I1C_dup,{old},0,12,|!UI?{new}.GageBoss_dup,{new},0,33,|!");
    encrypt_mapper(&index, fixture.as_bytes())?;
    let original = fs::read(&index)?;
    let file = home.join("mod.gpk");
    fs::write(&file, [193,131,42,158,1])?;
    let temp = library::import(home, &file, old)?;
    let mut m = library::load(&temp)?;
    m.id = "BossEnrageDozych".into();
    m.version = "0.1.2".into();
    let dir = home.join("mods/mod-BossEnrageDozych");
    fs::rename(&temp,&dir)?;
    fs::write(dir.join("manifest.json"),serde_json::to_vec(&m)?)?;
    enable(&index,&dir)?;
    let staged = home.join("stage/mod-BossEnrageDozych");
    fs::create_dir_all(&staged)?;
    m.target_package = new.into();
    m.version = "0.1.5".into();
    fs::write(staged.join("manifest.json"),serde_json::to_vec(&m)?)?;
    fs::copy(file, staged.join("payload.gpk"))?;
    update(&index,&dir,&staged,"0.1.2")?;
    let map = CompositeMapperFile::open(&index)?;
    assert_eq!(map.get(old).unwrap().filename,"Tex");
    assert!(map.get(new).unwrap().filename.starts_with("DMM_"));
    disable(&index,&dir)?;
    assert_eq!(fs::read(index)?,original);
    Ok(())
}

#[path = "repair.rs"]
mod repair;
pub use repair::reconcile;
