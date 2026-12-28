use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/Dozych.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let dest = out.join(if msvc { "icon.res" } else { "icon.o" });
    let mut cmd = if msvc {
        let kits = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
            .join(r"Windows Kits\10\bin");
        let rc = fs::read_dir(kits).into_iter().flatten().flatten()
            .map(|e| e.path().join(r"x64\rc.exe")).filter(|p| p.is_file())
            .max().unwrap_or_else(|| PathBuf::from("rc.exe"));
        let mut c = Command::new(rc);
        c.args(["/nologo", "/fo"]).arg(&dest).arg("app.rc");
        c
    } else {
        let mut c = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        c.args(["-i", "app.rc", "-O", "coff", "-o"]).arg(&dest);
        c
    };
    assert!(cmd.current_dir("assets").status().expect("Windows SDK rc.exe or GNU windres required").success());
    println!("cargo:rustc-link-arg-bin=DozychModManager={}", dest.display());
}
