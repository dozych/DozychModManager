use dozych_mod_manager::{
    library,
    manifest::{Manifest, digest},
};
use std::{
    fs,
    io::{self, Read},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
};

#[derive(serde::Deserialize, Clone)]
pub struct Item {
    #[serde(skip)]
    revision: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub target_package: String,
    pub sha256: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub screenshots: u8,
}
fn ensure(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("Некорректный пакет каталога"))
    }
}
const API: &str = "https://api.github.com/repos/dozych/DozychModManager";
const RAW: &str = "https://raw.githubusercontent.com/dozych/DozychModManager";

fn request(url: &str, limit: u64) -> io::Result<Vec<u8>> {
    let temp = tempfile::NamedTempFile::new()?;
    let curl =
        PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("Windows"))?)
            .join("System32/curl.exe");
    let status = std::process::Command::new(curl)
        .creation_flags(0x08000000)
        .args([
            "-q",
            "--fail",
            "--user-agent", "DozychModManager/0.2.7",
            "--header", "Cache-Control: no-cache",
            "--header", if url.contains("/contents/") { "Accept: application/vnd.github.raw+json" } else { "Accept: */*" },
            "--silent",
            "--connect-timeout",
            "8",
            "--max-time",
            "120",
            "--max-filesize",
            &limit.to_string(),
            "--output",
        ])
        .arg(temp.path())
        .arg(url)
        .status()?;
    ensure(status.success() && temp.as_file().metadata()?.len() <= limit)?;
    fs::read(temp.path())
}
fn parse(bytes: &[u8]) -> io::Result<Vec<Item>> {
    let list: Vec<Item> = serde_json::from_slice(bytes)?;
    let mut ids = std::collections::HashSet::new();
    for m in &list {
        ensure(
            (1..=100).contains(&m.id.len())
                && m.id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                && ids.insert(m.id.to_lowercase())
                && m.sha256.len() == 64
                && m.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                && m.screenshots <= 6
                && !m.name.trim().is_empty(),
        )?;
    }
    Ok(list)
}
fn nonce() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default().as_nanos()
}

fn fetch(file: &str, limit: u64) -> io::Result<Vec<u8>> {
    request(&format!("{RAW}/main/mods/{file}?t={}", nonce()), limit)
}

fn head(bytes: &[u8]) -> io::Result<String> {
    #[derive(serde::Deserialize)]
    struct Ref { object: Object }
    #[derive(serde::Deserialize)]
    struct Object { sha: String }
    let sha = serde_json::from_slice::<Ref>(bytes)?.object.sha;
    ensure(sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Ok(sha)
}

fn pinned(get: impl Fn(&str, u64) -> io::Result<Vec<u8>>, file: &str, rev: &str, limit: u64) -> io::Result<Vec<u8>> {
    get(&format!("{RAW}/{rev}/mods/{file}"), limit).or_else(|_| {
        get(&format!("{API}/contents/mods/{file}?ref={rev}"), limit)
    })
}

fn resolve(get: impl Fn(&str, u64) -> io::Result<Vec<u8>>) -> io::Result<Vec<Item>> {
    let rev = head(&get(&format!("{API}/git/ref/heads/main?t={}", nonce()), 65536)?)?;
    let bytes = pinned(get, "catalog.json", &rev, 1048576)?;
    let mut list = parse(&bytes)?;
    ensure(!list.is_empty())?;
    for m in &mut list { m.revision = rev.clone(); }
    Ok(list)
}

pub fn catalog() -> io::Result<Vec<Item>> {
    resolve(request).or_else(|_| {
        let list = parse(&fetch("catalog.json", 1048576)?)?;
        ensure(!list.is_empty())?;
        Ok(list)
    })
}

pub fn verified(list: &[Item]) -> bool { list.first().is_some_and(|m| !m.revision.is_empty()) }

pub fn source(list: &[Item]) -> &str {
    list.first().and_then(|m| m.revision.get(..7)).unwrap_or("резервный каталог")
}

fn package(m: &Item) -> io::Result<Vec<u8>> {
    let file = format!("{}.zip", m.id);
    let bytes = if m.revision.is_empty() {
        fetch(&file, 95 * 1024 * 1024)?
    } else {
        pinned(request, &file, &m.revision, 95 * 1024 * 1024)?
    };
    if !digest(&bytes).eq_ignore_ascii_case(&m.sha256) {
        return Err(io::Error::other("ZIP не совпадает с каталогом. Обновите каталог."));
    }
    Ok(bytes)
}

#[test]
fn catalog_tracks_head() {
    for ch in ["a", "b"] {
        let rev = ch.repeat(40);
        let items = resolve(|url, _| {
            if url.contains("/git/ref/") {
                return Ok(serde_json::json!({"object":{"sha":rev}}).to_string().into_bytes());
            }
            assert!(url.ends_with(&format!("/{rev}/mods/catalog.json")));
            Ok(include_bytes!("../../mods/catalog.json").to_vec())
        }).unwrap();
        assert!(items.iter().all(|m| m.revision == rev));
        assert_eq!(source(&items), &rev[..7]);
    }
    assert!(head(br#"{"object":{"sha":"../bad"}}"#).is_err());
}

pub fn save_zip(folder: &Path, m: &Item) -> io::Result<PathBuf> {
    let bytes = package(m)?;
    save_verified(folder, m, &bytes)
}
fn save_verified(folder: &Path, m: &Item, bytes: &[u8]) -> io::Result<PathBuf> {
    use io::Write;
    ensure(digest(bytes).eq_ignore_ascii_case(&m.sha256))?;
    ensure(
        !m.id.is_empty()
            && m.id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
    )?;
    let path = folder.join(format!("{}.zip", m.id));
    if path.try_exists()? {
        ensure(fs::metadata(&path)?.len() == bytes.len() as u64 && fs::read(&path)? == bytes)?;
        return Ok(path);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(&path)?;
    Ok(path)
}
pub fn download(home: &Path, m: &Item) -> io::Result<PathBuf> {
    let b = package(m)?;
    import(home, m, &b)
}
fn import(home: &Path, m: &Item, b: &[u8]) -> io::Result<PathBuf> {
    ensure(digest(b).eq_ignore_ascii_case(&m.sha256))?;
    let mut archive = zip::ZipArchive::new(io::Cursor::new(b))?;
    let mut data = vec![];
    archive
        .by_name("manifest.json")?
        .take(65537)
        .read_to_end(&mut data)?;
    let manifest = Manifest::parse(&data)?;
    ensure(
        manifest.id == m.id
            && manifest.version == m.version
            && manifest.name == m.name
            && manifest.target_package == m.target_package,
    )?;
    let t = tempfile::tempdir()?;
    let path = t.path().join("mod.zip");
    fs::write(&path, b)?;
    library::import(home, &path, "")
}
#[test]
fn repository() {
    assert!(parse(include_bytes!("../../mods/catalog.json")).is_ok());
    let mut v = serde_json::json!([{"id":"../x","name":"Demo","version":"1","target_package":"X","sha256":"0".repeat(64)}]);
    assert!(parse(v.to_string().as_bytes()).is_err());
    v[0]["id"] = "x".into();
    let item = parse(v.to_string().as_bytes()).unwrap();
    assert!(import(tempfile::tempdir().unwrap().path(), &item[0], b"bad").is_err());
}
#[test]
fn checked_zip_enters_library() -> io::Result<()> {
    use io::Write;
    let d = tempfile::tempdir()?;
    let bytes = [193, 131, 42, 158, 1];
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let json = serde_json::json!({"id":"demo","name":"Demo","version":"1","target_package":"X","files":[{"path":"demo.gpk","sha256":digest(&bytes)}]});
    writer.start_file("manifest.json", opts)?;
    writer.write_all(json.to_string().as_bytes())?;
    writer.start_file("demo.gpk", opts)?;
    writer.write_all(&bytes)?;
    let zip = writer.finish()?.into_inner();
    let mut item = Item {
        revision: String::new(),
        id: "demo".into(),
        name: "Demo".into(),
        version: "1".into(),
        target_package: "Y".into(),
        sha256: digest(&zip),
        author: String::new(),
        description: String::new(),
        summary: String::new(),
        size: 0,
        screenshots: 0,
    };
    assert!(import(d.path(), &item, &zip).is_err());
    item.target_package = "X".into();
    let file = save_verified(d.path(), &item, &zip)?;
    assert_eq!(fs::read(&file)?, zip);
    assert_eq!(save_verified(d.path(), &item, &zip)?, file);
    assert!(save_verified(d.path(), &item, b"broken").is_err());
    fs::write(&file, b"local")?;
    assert!(save_verified(d.path(), &item, &zip).is_err());
    assert_eq!(fs::read(&file)?, b"local");
    let dir = import(d.path(), &item, &zip)?;
    assert_eq!(library::load(&dir)?.id, "demo");
    Ok(())
}

pub fn screenshot(id: &str, n: usize) -> io::Result<eframe::egui::ColorImage> {
    let bytes = fetch(&format!("{id}-{n}.png"), 8388608)?;
    let mut r = image::ImageReader::with_format(io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    r.limits(limits);
    let pixels = r
        .decode()
        .map_err(io::Error::other)?
        .thumbnail(1200, 680)
        .to_rgba8();
    Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}
