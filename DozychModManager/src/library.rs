use crate::manifest::{Manifest, Payload, check, digest};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
pub fn load(dir: &Path) -> io::Result<Manifest> {
    let m = Manifest::parse(&fs::read(dir.join("manifest.json"))?)?;
    check(dir.file_name() == Some(std::ffi::OsStr::new(&format!("mod-{}", m.id))))?;
    Ok(m)
}
pub fn import(home: &Path, path: &Path, target: &str) -> io::Result<PathBuf> {
    let root = home.join("mods");
    fs::create_dir_all(&root)?;
    let tmp = tempfile::tempdir_in(&root)?;
    let (json, data) = if path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("zip"))
    {
        let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
        check(zip.len() <= 128)?;
        let mut names = std::collections::HashSet::new();
        for i in 0..zip.len() {
            let f = zip.by_index(i)?;
            let n = f.name();
            check(
                f.enclosed_name().is_some()
                    && !f.is_symlink()
                    && !n.contains(['\\', ':', '\0'])
                    && !n.split('/').any(|s| s == ".." || s == ".")
                    && names.insert(n.to_lowercase()),
            )?;
        }
        let mut read = |name: &str, max: u64| -> io::Result<Vec<u8>> {
            let mut b = vec![];
            zip.by_name(name)?.take(max + 1).read_to_end(&mut b)?;
            check(b.len() as u64 <= max)?;
            Ok(b)
        };
        let json = read("manifest.json", 65536)?;
        let m = Manifest::parse(&json)?;
        for n in 1..=5 {
            let name = format!("screenshot{n}.png");
            if names.contains(&name) {
                fs::write(tmp.path().join(&name), read(&name, 8388608)?)?;
            }
        }
        if names.contains("preview.png") {
            fs::write(
                tmp.path().join("preview.png"),
                read("preview.png", 8388608)?,
            )?;
        }
        (json, read(&m.files[0].path, 536870912)?)
    } else {
        check(
            path.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("gpk"))
                && path.metadata()?.len() <= 536870912,
        )?;
        let data = fs::read(path)?;
        let hash = digest(&data);
        let m = Manifest {
            id: hash[..16].into(),
            name: path.file_stem().unwrap().to_string_lossy().into(),
            version: "1".into(),
            target_package: target.into(),
            files: vec![Payload {
                path: "payload.gpk".into(),
                sha256: hash,
            }],
            author: String::new(),
            description: String::new(),
            client_versions: vec![],
            depends_on: vec![],
            conflicts: vec![],
        };
        (serde_json::to_vec(&m)?, data)
    };
    let m = Manifest::parse(&json)?;
    m.verify(&data)?;
    let dest = root.join(format!("mod-{}", m.id));
    check(!dest.try_exists()?)?;
    fs::write(tmp.path().join("manifest.json"), json)?;
    fs::write(tmp.path().join("payload.gpk"), data)?;
    fs::rename(tmp.path(), &dest)?;
    Ok(dest)
}
#[test]
fn traversal() {
    use io::Write;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("bad.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
    z.start_file("../outside", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(b"x").unwrap();
    z.finish().unwrap();
    assert!(import(d.path(), &p, "").is_err());
}
