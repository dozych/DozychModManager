use crate::{Library, is_gpk};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs::{self, File}, io::{self, Read, Write}, path::Path};

#[derive(Deserialize)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    files: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    path: String,
    target: String,
    sha256: String,
}

const MAX_MANIFEST: u64 = 256 * 1024;
const MAX_PAYLOAD: u64 = 8 * 1024 * 1024 * 1024;

impl Library {
    pub fn import_zip(&self, source: &Path) -> io::Result<()> {
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
        let mut archive = zip::ZipArchive::new(File::open(source)?).map_err(io::Error::other)?;
        let mut names = HashSet::new();
        if archive.len() > 1024 {
            return Err(invalid("Слишком много файлов в ZIP"));
        }
        for index in 0..archive.len() {
            let entry = archive.by_index(index).map_err(io::Error::other)?;
            if !entry.is_file() || entry.is_symlink() || !safe_name(entry.name())
                || !names.insert(entry.name().to_ascii_lowercase())
            {
                return Err(invalid("Недопустимый или повторяющийся путь в ZIP"));
            }
        }

        let mut bytes = Vec::new();
        archive.by_name("manifest.json").map_err(io::Error::other)?
            .take(MAX_MANIFEST + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MANIFEST {
            return Err(invalid("Слишком большой manifest.json"));
        }
        let manifest: Manifest = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if !safe_name(&manifest.id) || !manifest.id.bytes().all(|b| b.is_ascii_lowercase()
            || b.is_ascii_digit() || b == b'-')
            || manifest.name.trim().is_empty() || manifest.version.trim().is_empty()
            || manifest.files.is_empty()
        {
            return Err(invalid("Некорректный manifest.json"));
        }

        let destination = self.path.join(format!("{}.mod", manifest.id));
        if destination.try_exists()? {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Мод с таким ID уже импортирован"));
        }
        let staging = tempfile::tempdir_in(&self.path)?;
        let mut extracted = HashSet::new();
        let mut remaining = MAX_PAYLOAD;
        let mut buffer = vec![0; 128 * 1024];
        for package in manifest.files {
            if !safe_name(&package.path) || !is_gpk(Path::new(&package.path))
                || package.target.trim().is_empty() || !extracted.insert(package.path.to_ascii_lowercase())
                || package.sha256.len() != 64 || !package.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(invalid("Некорректная запись GPK в manifest.json"));
            }
            let mut input = archive.by_name(&package.path).map_err(io::Error::other)?;
            let size = input.size();
            if size < 4 || size > remaining {
                return Err(invalid("Недопустимый размер GPK"));
            }
            remaining -= size;
            let mut output = File::create_new(staging.path().join(&package.path))?;
            let mut tag = [0; 4];
            input.read_exact(&mut tag)?;
            if u32::from_le_bytes(tag) != 0x9E2A83C1 {
                return Err(invalid("Неверная сигнатура GPK"));
            }
            let mut digest = Sha256::new();
            digest.update(tag);
            output.write_all(&tag)?;
            let mut count = 4;
            loop {
                let chunk = input.read(&mut buffer)?;
                if chunk == 0 { break; }
                count += chunk as u64;
                if count > size {
                    return Err(invalid("Размер GPK отличается от записи ZIP"));
                }
                digest.update(&buffer[..chunk]);
                output.write_all(&buffer[..chunk])?;
            }
            if count != size || !format!("{:x}", digest.finalize()).eq_ignore_ascii_case(&package.sha256) {
                return Err(invalid("Размер или SHA-256 GPK не совпадает"));
            }
            output.sync_all()?;
        }
        let mut output = File::create_new(staging.path().join("manifest.json"))?;
        output.write_all(&bytes)?;
        output.sync_all()?;
        drop(output);
        fs::rename(staging.path(), destination)?;
        Ok(())
    }
}

fn safe_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    !stem.is_empty()
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !stem.starts_with("COM")
        && !stem.starts_with("LPT")
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_only_valid_packages() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let library = Library::open(directory.path().join("library"))?;
        let gpk = [0xc1, 0x83, 0x2a, 0x9e, 1, 2, 3];
        let expected = format!("{:x}", Sha256::digest(gpk));
        for (file, checksum, accepted) in [
            ("../package.gpk", expected.clone(), false),
            ("пакет.gpk", "0".repeat(64), false),
            ("пакет.gpk", expected.clone(), true),
            ("пакет.gpk", expected.clone(), false),
        ] {
            let source = directory.path().join("package.zip");
            let mut writer = zip::ZipWriter::new(File::create(&source)?);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("manifest.json", options)?;
            writer.write_all(serde_json::json!({
                "id": "test-mod", "name": "Проверка", "version": "1",
                "files": [{"path": file, "target": "Example", "sha256": checksum}]
            }).to_string().as_bytes())?;
            writer.start_file(file, options)?;
            writer.write_all(&gpk)?;
            writer.finish()?;
            assert_eq!(library.import_zip(&source).is_ok(), accepted);
        }
        assert_eq!(fs::read(library.path.join("test-mod.mod/пакет.gpk"))?, gpk);
        assert!(!directory.path().join("package.gpk").exists());
        Ok(())
    }
}
