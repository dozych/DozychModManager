use dozych_mod_manager::{installer, locate_index};
fn main() -> std::io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let home = std::path::PathBuf::from(args.next().unwrap());
    let index = locate_index(&std::path::PathBuf::from(args.next().unwrap()))?;
    println!("repaired {}", installer::reconcile(&home, &index)?);
    println!("remaining {}", installer::reconcile(&home, &index)?);
    Ok(())
}
