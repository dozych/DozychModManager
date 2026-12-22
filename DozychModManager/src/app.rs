use dozych_mod_manager::{installer, library, locate_index};
use eframe::egui;
use std::{
    fs,
    io::{self, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
};

fn pick(folder: bool) -> Option<String> {
    let script = if folder {
        "$d=New-Object Windows.Forms.FolderBrowserDialog;if($d.ShowDialog() -eq 'OK'){$d.SelectedPath}"
    } else {
        "$d=New-Object Windows.Forms.OpenFileDialog;$d.Filter='Mods|*.zip;*.gpk';if($d.ShowDialog() -eq 'OK'){$d.FileName}"
    };
    let output=std::process::Command::new("powershell.exe").creation_flags(0x08000000).args(["-NoProfile","-STA","-Command",&format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8;Add-Type -AssemblyName System.Windows.Forms;{script}")]).output().ok()?;
    let s = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!s.is_empty()).then_some(s)
}
#[derive(Default)]
pub struct App {
    client: String,
    target: String,
    source: String,
    status: String,
    confirm: bool,
}
impl App {
    pub fn new() -> Self {
        let client = ('C'..='Z')
            .map(|c| format!(r"{c}:\Phoenix-Launcher"))
            .find(|s| locate_index(Path::new(s)).is_ok())
            .unwrap_or_default();
        Self {
            client,
            ..Default::default()
        }
    }
    fn result(&mut self, home: &Path, r: io::Result<()>) {
        self.status = match r {
            Ok(()) => "Готово",
            Err(e) => {
                if let Ok(mut f) = fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(home.join("manager.log"))
                {
                    let _ = writeln!(f, "{e:?}");
                }
                "Не удалось выполнить операцию. Проверьте клиент и выбранный пакет."
            }
        }
        .into();
    }
    fn panel(&mut self, ui: &mut egui::Ui, home: &Path) -> io::Result<()> {
        ui.set_width(ui.available_width());
        ui.heading("Dozych   /   Моды Phoenix");
        ui.add_space(16.);
        ui.horizontal(|ui| {
            ui.label("Клиент");
            ui.text_edit_singleline(&mut self.client);
            if ui.button("Выбрать…").clicked()
                && let Some(s) = pick(true)
            {
                self.client = s;
            }
        });
        let index = locate_index(Path::new(&self.client)).ok();
        ui.label(if index.is_some() {
            "Клиент найден"
        } else {
            "Выберите папку клиента"
        });
        ui.separator();
        if let Some(p) = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            self.source = p.to_string_lossy().into();
        }
        ui.label("Перетащите ZIP или GPK в окно");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.source);
            if ui.button("Обзор…").clicked()
                && let Some(s) = pick(false)
            {
                self.source = s;
            }
            if ui.button("Импорт").clicked() {
                self.result(
                    home,
                    library::import(home, Path::new(&self.source), self.target.trim()).map(|_| ()),
                );
            }
        });
        if self.source.to_lowercase().ends_with(".gpk") {
            ui.horizontal(|ui| {
                ui.label("Целевой пакет (CompositeName)");
                ui.text_edit_singleline(&mut self.target);
            });
        }
        ui.add_space(16.);
        ui.heading("Моя библиотека");
        let mods = home.join("mods");
        fs::create_dir_all(&mods)?;
        for item in fs::read_dir(mods)? {
            let dir = item?.path();
            let Ok(m) = library::load(&dir) else { continue };
            let active = dir.join("backup.json").exists();
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(&m.name);
                    ui.label(&m.version);
                    if let Some(i) = &index {
                        if ui
                            .button(if active {
                                "Отключить"
                            } else {
                                "Установить"
                            })
                            .clicked()
                        {
                            self.result(
                                home,
                                if active {
                                    installer::disable(i, &dir)
                                } else {
                                    installer::enable(i, &dir)
                                },
                            );
                        }
                        if ui.button("Удалить").clicked() {
                            self.result(home, installer::remove(i, &dir));
                        }
                    }
                });
                ui.label(m.target_package);
            });
        }
        ui.separator();
        if let Some(i) = &index {
            if ui.button("Восстановить индекс до установки").clicked()
            {
                self.confirm = true;
            }
            if self.confirm {
                ui.label("Заменить весь индекс последней копией? Более поздние изменения будут потеряны.");
                if ui.button("Подтвердить восстановление").clicked() {
                    self.confirm = false;
                    self.result(home, dozych_mod_manager::backup::restore(home, i));
                }
                if ui.button("Отмена").clicked() {
                    self.confirm = false;
                }
            }
        }
        ui.label(&self.status);
        Ok(())
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::Frame::new().inner_margin(24).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(p) = std::env::var_os("APPDATA") {
                    let h = PathBuf::from(p).join("DozychModManager");
                    if let Err(e) = self.panel(ui, &h) {
                        self.result(&h, Err(e));
                        ui.label(&self.status);
                    }
                } else {
                    ui.label("Нет доступа к папке приложения");
                }
            });
        });
    }
}
#[test]
fn initial() {
    assert!(App::default().source.is_empty());
}
