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
pub fn enable(index: &Path, dir: &Path) -> io::Result<()> {
    let home = dir.parent().unwrap().parent().unwrap();
    let _guard = lock(home)?;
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
    let record = format!(
        "{},{},{},{},|",
        e.object_path, e.composite_name, e.offset, e.size
    );
    let original = text
        .split_inclusive('!')
        .find(|s| s.starts_with(&format!("{}?", e.filename)) && s.contains(&record))
        .ok_or_else(|| io::Error::other("Неизвестный формат"))?;
    let remaining = original.replacen(&record, "", 1);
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
    let remaining = if remaining.ends_with("?!") {
        String::new()
    } else {
        remaining
    };
    let next = text.replacen(original, &format!("{remaining}{added}"), 1);
    let c = Change {
        client: index.canonicalize()?,
        original: original.into(),
        remaining,
        added,
        before,
        after: digest(next.as_bytes()),
    };
    for item in fs::read_dir(home.join("mods"))? {
        let p = item?.path().join("backup.json");
        if p.try_exists()? {
            let prev: Change = serde_json::from_slice(&fs::read(p)?)?;
            check(prev.client != c.client)?;
        }
    }
    crate::backup::save(home, index, &c.before)?;
    atomic(&journal, &serde_json::to_vec(&c)?, false)?;
    atomic(&dest, &bytes, false)?;
    commit(index, &next, &c.before)
}
pub use enable as install;
pub fn disable(index: &Path, dir: &Path) -> io::Result<()> {
    let _guard = lock(dir.parent().unwrap().parent().unwrap())?;
    undo(index, dir)
}
fn undo(index: &Path, dir: &Path) -> io::Result<()> {
    let journal = dir.join("backup.json");
    let c: Change = serde_json::from_slice(&fs::read(&journal)?)?;
    let m = library::load(dir)?;
    check(index.canonicalize()? == c.client)?;
    let dest = index
        .parent()
        .unwrap()
        .join(format!("DMM_{}.gpk", &digest(m.id.as_bytes())[..20]));
    let old = digest(&fs::read(index)?);
    if old != c.before {
        let text = plain(index)?;
        let pair = format!("{}{}", c.remaining, c.added);
        check(text.matches(&pair).count() == 1)?;
        let restored = text.replacen(&pair, &c.original, 1);
        commit(index, &restored, &old)?;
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
    for name in ["payload.gpk", "preview.png", "manifest.json"] {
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
