use dozych_mod_manager::{installer, library, manifest::digest, mapper::CompositeMapperFile};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

#[test]
#[ignore = "uses local Phoenix files"]
fn phoenix_zip_interruption() -> io::Result<()> {
    if let Some(path) = std::env::var_os("DMM_TEST_CHILD") {
        let root = Path::new(&path);
        return installer::install(&root.join("index.dat"), &root.join("mods/mod-demo"));
    }
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let index = root.join("index.dat");
    let bytes = fs::read("tests/fixtures/ChargeBarDozych.gpk")?;
    let base = fs::read("tests/fixtures/CompositePackageMapper.dat")?;
    fs::write(&index, &base)?;
    let zip = root.join("Мод.zip");
    let target = "c7a706fb_73c25aca_1d924";
    let json = serde_json::json!({"id":"demo","name":"Демо","version":"1","target_package":target,"files":[{"path":"data/mod.gpk","sha256":digest(&bytes)}]});
    let mut z = zip::ZipWriter::new(fs::File::create(&zip)?);
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("manifest.json", opts)?;
    z.write_all(json.to_string().as_bytes())?;
    z.start_file("data/mod.gpk", opts)?;
    z.write_all(&bytes)?;
    z.finish()?;
    let dir = library::import(root, &zip, "")?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", "phoenix_zip_interruption"])
        .env("DMM_TEST_CHILD", root)
        .spawn()?;
    while !dir.join("backup.json").exists() {
        assert!(child.try_wait()?.is_none());
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    child.kill()?;
    child.wait()?;
    assert_eq!(fs::read(&index)?, base);
    installer::disable(&index, &dir)?;
    installer::install(&index, &dir)?;
    let map = CompositeMapperFile::open(&index)?;
    let entry = map.get(target).unwrap();
    assert_eq!(
        fs::read(root.join(format!("{}.gpk", entry.filename)))?,
        bytes
    );
    installer::remove(&index, &dir)?;
    assert_eq!(fs::read(index)?, base);
    Ok(())
}
