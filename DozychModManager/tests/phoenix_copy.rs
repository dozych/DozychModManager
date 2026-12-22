use dozych_mod_manager::{Library, LooseAction, LooseState, locate_index};
use std::{env, fs, io, path::PathBuf};

#[test]
#[ignore = "requires a disposable Phoenix-Launcher copy and two GPK fixtures"]
fn independent_install_disable_reenable_and_rollback() -> io::Result<()> {
    let fixture = PathBuf::from(env::var_os("DOZYCH_PHOENIX_FIXTURE").expect("fixture path"));
    let index = locate_index(&fixture.join("Phoenix-Launcher"))?;
    let baseline = fs::read(&index)?;
    let scratch = tempfile::tempdir_in(&fixture)?;
    let local_library = scratch.path().join("library");
    let library = Library::open(local_library.clone())?;
    let names = ["GameStatRemastered.gpk", "ChargeBarDozych.gpk"];
    for name in names {
        library.import_gpk(&fixture.join("fixtures").join(name))?;
    }
    let first = local_library.join(names[0]);
    let second = local_library.join(names[1]);
    let active = index.parent().unwrap().join("_Mods");
    fs::create_dir_all(&active)?;
    let other_path = active.join("Untouched.gpk");
    fs::write(&other_path, b"external package")?;
    let unrelated = local_library.join("Untouched.gpk");
    fs::copy(&first, &unrelated)?;
    assert!(matches!(library.loose_state(&index, &unrelated)?, LooseState::Conflict));
    assert!(library.change_loose(&index, &unrelated, LooseAction::Enable).is_err());
    library.change_loose(&index, &first, LooseAction::Enable)?;
    library.change_loose(&index, &second, LooseAction::Enable)?;
    assert_eq!(fs::read(active.join(names[0]))?, fs::read(&first)?);
    assert_eq!(fs::read(active.join(names[1]))?, fs::read(&second)?);
    library.change_loose(&index, &first, LooseAction::Disable)?;
    assert!(!active.join(names[0]).exists());
    assert_eq!(fs::read(active.join(names[1]))?, fs::read(&second)?);
    library.change_loose(&index, &first, LooseAction::Enable)?;
    assert_eq!(fs::read(active.join(names[0]))?, fs::read(&first)?);
    library.change_loose(&index, &second, LooseAction::Rollback)?;
    assert!(!active.join(names[1]).exists());
    assert_eq!(fs::read(active.join(names[0]))?, fs::read(&first)?);
    library.change_loose(&index, &first, LooseAction::Rollback)?;
    assert!(!active.join(names[0]).exists());
    assert_eq!(fs::read(&other_path)?, b"external package");
    assert_eq!(fs::read(&index)?, baseline);
    Ok(())
}
