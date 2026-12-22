use dozych_mod_manager::manifest::digest;
use eframe::egui;
use serde::Deserialize;
use std::{
    fs,
    io::{self, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/dozych/DozychModManager/releases/latest";
const ROOT: &str = "https://github.com/dozych/DozychModManager/releases/download";
const EXE: &str = "DozychModManager.exe";
const LIMIT: u64 = 128 * 1024 * 1024;

fn check(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("Invalid manager release"))
    }
}
fn version(s: &str) -> io::Result<[u32; 3]> {
    let mut it = s.split('.');
    let mut v = [0; 3];
    for part in &mut v {
        let n = it.next().unwrap_or_default();
        check(
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && (n.len() == 1 || !n.starts_with('0')),
        )?;
        *part = n.parse().map_err(io::Error::other)?;
    }
    check(it.next().is_none())?;
    Ok(v)
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}
#[derive(Clone, Debug)]
struct Update {
    tag: String,
    sha: String,
    size: u64,
}
fn parse(json: &[u8], current: &str) -> io::Result<Option<Update>> {
    let r: Release = serde_json::from_slice(json)?;
    check(!r.draft && !r.prerelease)?;
    let tag = r.tag_name;
    let latest = version(tag.strip_prefix('v').unwrap_or_default())?;
    if latest <= version(current)? {
        return Ok(None);
    }
    let mut assets = r.assets.into_iter().filter(|a| a.name == EXE);
    let a = assets
        .next()
        .ok_or_else(|| io::Error::other("Missing Windows executable"))?;
    let sha = a
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .unwrap_or_default();
    check(
        assets.next().is_none()
            && (1024..=LIMIT).contains(&a.size)
            && sha.len() == 64
            && sha.bytes().all(|c| c.is_ascii_hexdigit()),
    )?;
    Ok(Some(Update {
        tag,
        sha: sha.to_ascii_lowercase(),
        size: a.size,
    }))
}
fn fetch(url: &str, max: u64) -> io::Result<Vec<u8>> {
    let file = tempfile::NamedTempFile::new()?;
    let curl = PathBuf::from(
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("SystemRoot"))?,
    )
    .join("System32/curl.exe");
    let status = Command::new(curl)
        .creation_flags(0x08000000)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--user-agent",
            concat!("DozychModManager/", env!("CARGO_PKG_VERSION")),
            "--connect-timeout",
            "8",
            "--max-time",
            if url == API { "15" } else { "180" },
            "--max-filesize",
            &max.to_string(),
            "--output",
        ])
        .arg(file.path())
        .arg(url)
        .status()?;
    check(status.success() && file.as_file().metadata()?.len() <= max)?;
    fs::read(file.path())
}
fn latest() -> io::Result<Option<Update>> {
    parse(&fetch(API, 1048576)?, VERSION)
}
fn verify(update: &Update, b: &[u8]) -> io::Result<()> {
    check(
        b.len() as u64 == update.size
            && b.starts_with(b"MZ")
            && b.len() >= 64
            && digest(b) == update.sha,
    )?;
    let off = u32::from_le_bytes(b[60..64].try_into().unwrap()) as usize;
    check(
        b.get(off..)
            .is_some_and(|p| p.starts_with(b"PE\0\0\x64\x86") && p.get(24..26) == Some(&[11, 2])),
    )
}
fn download(u: &Update) -> io::Result<Vec<u8>> {
    let b = fetch(&format!("{ROOT}/{}/{EXE}", u.tag), u.size)?;
    verify(u, &b)?;
    Ok(b)
}
const RESTART: &str = "DOZYCH_UPDATE_PARENT";
fn marker(exe: &Path, id: u32) -> PathBuf {
    exe.with_extension(format!("ready-{id}"))
}
fn ready() {
    if let Ok(s) = std::env::var(RESTART)
        && let Ok(pid) = s.parse::<u32>()
        && let Ok(me) = std::env::current_exe()
    {
        let _ = fs::File::create_new(marker(&me, pid));
    }
}
// Keep the previous image next to the executable. Never remove a user's existing backup.
fn swap(exe: &Path, bytes: &[u8], mut cmd: Command) -> io::Result<()> {
    let parent = exe
        .parent()
        .ok_or_else(|| io::Error::other("Invalid path"))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".dozych-")
        .suffix(".tmp")
        .tempfile_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    check(fs::read(tmp.path())? == bytes)?;
    let id = std::process::id();
    let backup = tmp.path().with_extension(format!("v{VERSION}.bak"));
    let ok = marker(exe, id);
    check(!backup.try_exists()? && !ok.try_exists()?)?;
    fs::rename(exe, &backup)?;
    if let Err(e) = tmp.persist_noclobber(exe) {
        fs::rename(&backup, exe)?;
        return Err(e.error);
    }
    let outcome = (|| -> io::Result<()> {
        let mut child = cmd.env(RESTART, id.to_string()).spawn()?;
        let start = Instant::now();
        loop {
            if child.try_wait()?.is_some() {
                break;
            }
            if ok.is_file() {
                let _ = fs::remove_file(&ok);
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(40) {
                child.kill()?;
                child.wait()?;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(io::Error::other("New version failed to start"))
    })();
    if outcome.is_err() {
        check(fs::read(exe)? == bytes)?;
        fs::rename(&backup, exe)?;
    }
    outcome
}
fn install(update: Update, client: String, installed: bool) -> io::Result<()> {
    let me = std::env::current_exe()?;
    let own_hash = digest(&fs::read(&me)?);
    let b = download(&update)?;
    let appdata =
        PathBuf::from(std::env::var_os("APPDATA").ok_or_else(|| io::Error::other("APPDATA"))?)
            .join("DozychModManager");
    fs::create_dir_all(&appdata)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(appdata.join("update.lock"))?;
    lock.try_lock().map_err(io::Error::other)?;
    check(digest(&fs::read(&me)?) == own_hash)?;
    let mut cmd = Command::new(&me);
    cmd.env("DOZYCH_RESTART_CLIENT", client);
    if installed {
        cmd.arg("--installed");
    }
    swap(&me, &b, cmd)
}
enum State {
    Idle,
    Checking(thread::JoinHandle<io::Result<Option<Update>>>),
    Current,
    Available(Update),
    Failed,
    Installing(thread::JoinHandle<io::Result<()>>),
    InstallFailed,
    Done,
}
pub struct Updater {
    state: State,
    dialog: bool,
    first: bool,
}
impl Default for Updater {
    fn default() -> Self {
        Self {
            state: State::Idle,
            dialog: false,
            first: true,
        }
    }
}
impl Updater {
    pub fn start(&mut self) {
        self.state = State::Checking(thread::spawn(latest));
    }
    pub fn installing(&self) -> bool {
        matches!(self.state, State::Installing(_))
    }
    pub fn busy(&self) -> bool {
        matches!(self.state, State::Installing(_) | State::Done)
    }
    pub fn tick(&mut self, ctx: &egui::Context) {
        if self.first {
            self.first = false;
            ready();
        }
        if matches!(self.state, State::Checking(_) | State::Installing(_)) {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
        if let State::Checking(j) = &self.state
            && j.is_finished()
        {
            let State::Checking(j) = std::mem::replace(&mut self.state, State::Failed) else {
                unreachable!()
            };
            self.state = match j.join() {
                Ok(Ok(Some(u))) => State::Available(u),
                Ok(Ok(None)) => State::Current,
                _ => State::Failed,
            };
        }
        if let State::Installing(j) = &self.state
            && j.is_finished()
        {
            let State::Installing(j) = std::mem::replace(&mut self.state, State::InstallFailed)
            else {
                unreachable!()
            };
            if matches!(j.join(), Ok(Ok(()))) {
                self.state = State::Done;
            }
        }
        if matches!(self.state, State::Done) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    pub fn link(&mut self, ui: &mut egui::Ui) {
        let title = match &self.state {
            State::Available(u) => format!("Обновить менеджер • {}", u.tag),
            _ => "Обновить менеджер".to_owned(),
        };
        if ui
            .link(title)
            .on_hover_text(format!("Текущая версия {VERSION}"))
            .clicked()
        {
            self.dialog = true;
        }
    }
    pub fn show(&mut self, ctx: &egui::Context, client: &str, installed: bool, blocked: bool) {
        if !self.dialog {
            return;
        }
        let modal=egui::Modal::new(egui::Id::unique("manager_update")).show(ctx,|ui|{
 ui.set_width(410.);
 ui.heading("Обновление менеджера");
 ui.label(format!("Установлена версия {VERSION}"));
 ui.separator();
 match &self.state{
 State::Checking(_)=>{ui.spinner();ui.label("Проверяем GitHub…");}
 State::Installing(_)|State::Done=>{ui.spinner();ui.label("Скачиваем и проверяем файл. Менеджер перезапустится автоматически.");}
 State::Available(u)=>{
 ui.label(format!("Доступна версия {}  ·  {:.1} МБ",u.tag,u.size as f64/1048576.));
 ui.label("Программа перезапустится. Моды и настройки сохранятся.");
 if blocked{ui.label("Дождитесь завершения операции с модом.");}
 if ui.add_enabled(!blocked,egui::Button::new("Обновить менеджер")).clicked(){
 let u=u.clone();let client=client.to_owned();
 self.state=State::Installing(thread::spawn(move||install(u,client,installed)));
 }
 }
 _=>{
 ui.label(match self.state{State::Current=>"У вас последняя версия.",State::InstallFailed=>"Обновление не удалось. Проверьте подключение и доступ к папке программы.",_=>"Не удалось проверить обновления."});
 if ui.button("Проверить ещё раз").clicked(){self.start();}
 }
 }
 if !self.busy(){ui.hyperlink_to("Релизы на GitHub","https://github.com/dozych/DozychModManager/releases");ui.button("Закрыть").clicked()}else{false}
 });
        if !self.busy() && (modal.inner || modal.should_close()) {
            self.dialog = false;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn releases() {
        let mut r = serde_json::json!({"tag_name":"v0.10.0","draft":false,"prerelease":false,"assets":[{"name":EXE,"size":6000000,"digest":format!("sha256:{}","1".repeat(64))}]});
        let read = |r: &serde_json::Value, current: &str| parse(r.to_string().as_bytes(), current);
        assert!(read(&r, "0.9.9").unwrap().is_some());
        assert!(read(&r, "0.10.0").unwrap().is_none());
        assert!(read(&r, "1.0.0").unwrap().is_none());
        r["assets"][0]["digest"] = serde_json::Value::Null;
        assert!(read(&r, "0.9.9").is_err());
        for s in ["1.0", "1.2.3-rc", "1.2.3/../x", "v2.0.1", "1.2.3.4"] {
            assert!(version(s).is_err());
        }
    }
    #[test]
    fn child() {
        if std::env::var_os(RESTART).is_some() {
            ready();
            std::thread::sleep(Duration::from_millis(800));
        }
    }
    #[test]
    fn replace_and_rollback() -> io::Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("Тест менеджера.exe");
        let bytes = fs::read(std::env::current_exe()?)?;
        let info = Update {
            tag: "v1.0.0".into(),
            size: bytes.len() as u64,
            sha: digest(&bytes),
        };
        verify(&info, &bytes)?;
        let mut tampered = bytes.clone();
        tampered[100] ^= 1;
        assert!(verify(&info, &tampered).is_err());
        fs::write(&path, b"previous")?;
        assert!(swap(&path, b"broken", Command::new(&path)).is_err());
        assert_eq!(fs::read(&path)?, b"previous");
        let mut fail = Command::new(&path);
        fail.args(["--exact", "no_test"]);
        assert!(swap(&path, &bytes, fail).is_err());
        assert_eq!(fs::read(&path)?, b"previous");
        let mut cmd = Command::new(&path);
        cmd.args(["--exact", "updater::tests::child"]);
        swap(&path, &bytes, cmd)?;
        assert_eq!(digest(&fs::read(&path)?), info.sha);
        thread::sleep(Duration::from_millis(1000));
        Ok(())
    }
}
