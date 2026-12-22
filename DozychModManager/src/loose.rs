use crate::{Library, is_gpk};
use sha2::{Digest, Sha256};
use std::{fs::{self, File, OpenOptions}, io::{self, Seek}, path::{Path, PathBuf}};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LooseState {
    Available,
    Enabled,
    Disabled,
    Conflict,
}

pub enum LooseAction {
    Enable,
    Disable,
    Rollback,
}

struct Deployment {
    active: PathBuf,
    stored: PathBuf,
}

impl Deployment {
    fn state(&self) -> io::Result<LooseState> {
        let active = regular_file(&self.active)?;
        let stored = regular_file(&self.stored)?;
        Ok(match (active, stored) {
            (false, false) => LooseState::Available,
            (false, true) => LooseState::Disabled,
            (true, true) if same_file::is_same_file(&self.active, &self.stored)? => LooseState::Enabled,
            _ => LooseState::Conflict,
        })
    }
}

impl Library {
    fn loose_paths(&self, index: &Path, source: &Path) -> io::Result<Deployment> {
        let name = source.file_name().filter(|_| source.parent() == Some(&self.path)
            && is_gpk(source)).ok_or_else(|| io::Error::other("Выберите отдельный GPK из библиотеки"))?;
        let cooked = index.parent().filter(|_| index.file_name().is_some_and(|name|
            name.eq_ignore_ascii_case("CompositePackageMapper.dat")))
            .ok_or_else(|| io::Error::other("Сначала выберите клиент"))?;
        let active = cooked.join("_Mods");
        let stored = cooked.parent().ok_or_else(|| io::Error::other("Некорректная папка клиента"))?
            .join("DozychModManager");
        check_directory(&active)?;
        check_directory(&stored)?;
        Ok(Deployment { active: active.join(name), stored: stored.join(name).with_extension("package") })
    }

    pub fn loose_state(&self, index: &Path, source: &Path) -> io::Result<LooseState> {
        self.loose_paths(index, source)?.state()
    }

    pub fn change_loose(&self, index: &Path, source: &Path, action: LooseAction) -> io::Result<()> {
        let files = self.loose_paths(index, source)?;
        let stored_dir = files.stored.parent().expect("deployment storage directory");
        fs::create_dir_all(stored_dir)?;
        let lock_path = stored_dir.join("manager.lock");
        regular_file(&lock_path)?;
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path)?;
        lock.try_lock().map_err(|error| io::Error::other(format!("Клиент занят: {error}")))?;
        let state = files.state()?;
        if state == LooseState::Conflict {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Одноимённый GPK уже существует в _Mods"));
        }
        match action {
            LooseAction::Enable if state != LooseState::Enabled => {
                if !regular_file(source)? {
                    return Err(io::Error::new(io::ErrorKind::NotFound, "GPK отсутствует в библиотеке"));
                }
                let expected = checksum(&mut File::open(source)?)?;
                fs::create_dir_all(files.active.parent().expect("deployment directory"))?;
                if state == LooseState::Available {
                    let mut staged = tempfile::NamedTempFile::new_in(stored_dir)?;
                    io::copy(&mut File::open(source)?, staged.as_file_mut())?;
                    staged.as_file().sync_all()?;
                    staged.as_file_mut().rewind()?;
                    verify_checksum(staged.as_file_mut(), expected)?;
                    staged.persist_noclobber(&files.stored).map_err(|error| error.error)?;
                } else {
                    verify_checksum(&mut File::open(&files.stored)?, expected)?;
                }
                if let Err(error) = fs::hard_link(&files.stored, &files.active) {
                    if state == LooseState::Available {
                        fs::remove_file(&files.stored)?;
                    }
                    return Err(error);
                }
            }
            LooseAction::Disable | LooseAction::Rollback => {
                if state == LooseState::Enabled {
                    fs::remove_file(&files.active)?;
                }
                if matches!(action, LooseAction::Rollback) && state != LooseState::Available {
                    fs::remove_file(&files.stored)?;
                }
            }
            LooseAction::Enable => {}
        }
        Ok(())
    }
}

fn checksum(file: &mut File) -> io::Result<[u8; 32]> {
    let mut digest = Sha256::new();
    io::copy(file, &mut digest)?;
    Ok(digest.finalize().into())
}

fn verify_checksum(file: &mut File, expected: [u8; 32]) -> io::Result<()> {
    if checksum(file)? == expected {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "SHA-256 копии GPK не совпадает с библиотекой"))
}

fn regular_file(path: &Path) -> io::Result<bool> {
    check_type(path, |metadata| metadata.is_file())
}

fn check_directory(path: &Path) -> io::Result<()> {
    check_type(path, |metadata| metadata.is_dir()).map(|_| ())
}

fn check_type(path: &Path, expected: impl FnOnce(&fs::Metadata) -> bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if expected(&metadata) && !is_link(&metadata) => Ok(true),
        Ok(_) => Err(io::Error::other(format!("Недопустимый путь: {}", path.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}
