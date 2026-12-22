#![forbid(unsafe_code)]
mod archive;
mod loose;
pub use loose::{LooseAction, LooseState};

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const INDEX: &str = "CookedPC/CompositePackageMapper.dat";

pub fn locate_index(root: &Path) -> io::Result<PathBuf> {
    if !root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "Укажите папку клиента"));
    }
    for relative in [INDEX, "S1Game/CookedPC/CompositePackageMapper.dat", "Game/S1Game/CookedPC/CompositePackageMapper.dat"] {
        let candidate = root.join(relative);
        match fs::metadata(&candidate) {
            Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {
                return candidate.canonicalize();
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "Игровой индекс не найден"))
}

pub struct Library {
    path: PathBuf,
}

impl Library {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    pub fn packages(&self) -> io::Result<Vec<PathBuf>> {
        let mut packages = Vec::new();
        for entry in fs::read_dir(&self.path)? {
            let entry = entry?;
            if entry.file_type()?.is_file() && is_gpk(&entry.path()) {
                packages.push(entry.path());
            } else if entry.file_type()?.is_dir() && entry.path().extension().is_some_and(|ext| ext == "mod") {
                packages.push(entry.path().with_extension(""));
            }
        }
        packages.sort();
        Ok(packages)
    }

    pub fn import_gpk(&self, source: &Path) -> io::Result<()> {
        let name = source.file_name().filter(|_| is_gpk(source)).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Выберите файл .gpk")
        })?;
        let mut input = File::open(source)?;
        if !input.metadata()?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Ожидается обычный файл"));
        }
        let mut tag = [0; 4];
        input.read_exact(&mut tag)?;
        if u32::from_le_bytes(tag) != 0x9E2A83C1 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Неверная сигнатура GPK"));
        }
        input.seek(SeekFrom::Start(0))?;
        let mut pending = tempfile::NamedTempFile::new_in(&self.path)?;
        io::copy(&mut input, pending.as_file_mut())?;
        pending.as_file().sync_all()?;
        pending.persist_noclobber(self.path.join(name)).map_err(|error| error.error)?;
        Ok(())
    }
}

fn is_gpk(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gpk"))
}
pub mod manifest;
pub mod library;
pub mod installer;
pub mod mapper;
pub mod backup;
