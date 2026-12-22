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

use crate::remote;
use egui::{Align, Color32 as C, Frame, Layout, RichText as R, Ui, vec2};
const WHITE: C = C::from_rgb(240, 242, 252);
const MUTED: C = C::from_rgb(163, 169, 193);
const ACCENT: C = C::from_rgb(184, 164, 255);
const MINT: C = C::from_rgb(111, 224, 190);
const DARK: C = C::from_rgb(19, 20, 30);
const TILE: C = C::from_rgb(33, 35, 50);
fn button(ui: &mut Ui, label: &str, primary: bool) -> bool {
    ui.add(
        egui::Button::new(R::new(label).size(14.).strong().color(if primary {
            DARK
        } else {
            WHITE
        }))
        .fill(if primary {
            ACCENT
        } else {
            C::from_rgb(53, 56, 77)
        })
        .corner_radius(8)
        .min_size(vec2(0., 34.)),
    )
    .clicked()
}
fn card() -> Frame {
    Frame::new().fill(TILE).corner_radius(13).inner_margin(15)
}
fn icon(ui: &mut Ui, color: C, size: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 10, color.gamma_multiply(0.15));
    for i in 0..3 {
        let c = r.center() + vec2(0., size * (0.14 - i as f32 * 0.14));
        let w = size * 0.29;
        let h = size * 0.14;
        p.add(egui::Shape::convex_polygon(
            vec![
                c - vec2(w, 0.),
                c - vec2(0., h),
                c + vec2(w, 0.),
                c + vec2(0., h),
            ],
            color.gamma_multiply(0.45 + 0.27 * i as f32),
            egui::Stroke::new(1.5, TILE),
        ));
    }
}
struct Row {
    name: String,
    version: String,
    target: String,
    dir: Option<PathBuf>,
    active: bool,
    remote: Option<remote::Item>,
}
enum Job {
    Catalog(io::Result<Vec<remote::Item>>),
    Install(io::Result<()>),
}
#[derive(Default)]
pub struct App {
    client: String,
    target: String,
    source: String,
    status: String,
    query: String,
    installed: bool,
    confirm: bool,
    delete: Option<PathBuf>,
    online: Vec<remote::Item>,
    network: String,
    downloading: bool,
    job: Option<std::thread::JoinHandle<Job>>,
    previews: std::collections::HashMap<PathBuf, Option<egui::TextureHandle>>,
}
impl App {
    pub fn new() -> Self {
        let client = ('C'..='Z')
            .map(|c| format!(r"{c}:\Phoenix-Launcher"))
            .find(|s| locate_index(Path::new(s)).is_ok())
            .unwrap_or_default();
        let mut a = Self {
            client,
            installed: std::env::args_os().any(|a| a == "--installed"),
            ..Default::default()
        };
        a.refresh();
        a
    }
    fn refresh(&mut self) {
        self.network = "Загрузка каталога…".into();
        self.job = Some(std::thread::spawn(|| Job::Catalog(remote::catalog())));
    }
    fn result(&mut self, h: &Path, r: io::Result<()>, ok: &str) {
        self.status = match r {
            Ok(()) => ok.to_owned(),
            Err(e) => {
                if let Ok(mut f) = fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(h.join("manager.log"))
                {
                    let _ = writeln!(f, "{e:?}");
                }
                "Не удалось выполнить операцию. Проверьте пакет и папку клиента.".into()
            }
        };
    }
    fn rows(&self, h: &Path) -> io::Result<Vec<Row>> {
        let mods = h.join("mods");
        fs::create_dir_all(&mods)?;
        let mut rows = vec![];
        let mut ids = std::collections::HashSet::new();
        for entry in fs::read_dir(mods)? {
            let dir = entry?.path();
            let Ok(m) = library::load(&dir) else { continue };
            ids.insert(m.id.to_lowercase());
            rows.push(Row {
                name: m.name,
                version: m.version,
                target: m.target_package,
                active: dir.join("backup.json").exists(),
                dir: Some(dir),
                remote: None,
            });
        }
        for m in &self.online {
            if !ids.contains(&m.id.to_lowercase()) {
                rows.push(Row {
                    name: m.name.clone(),
                    version: m.version.clone(),
                    target: m.target_package.clone(),
                    active: false,
                    dir: None,
                    remote: Some(m.clone()),
                });
            }
        }
        rows.sort_by_cached_key(|m| m.name.to_lowercase());
        Ok(rows)
    }
    fn panel(&mut self, ui: &mut Ui, h: &Path) -> io::Result<()> {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            match self
                .job
                .take()
                .unwrap()
                .join()
                .map_err(|_| io::Error::other("Загрузка прервана"))?
            {
                Job::Catalog(Ok(list)) => {
                    self.network = format!("GitHub   ·   {} в каталоге", list.len());
                    self.online = list;
                }
                Job::Catalog(Err(_)) => self.network = "Каталог недоступен".into(),
                Job::Install(r) => {
                    self.downloading = false;
                    self.installed = r.is_ok();
                    self.query.clear();
                    self.result(h, r, "Мод установлен");
                }
            }
        }
        let busy = self.downloading;
        if self.job.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
        }
        if !busy
            && let Some(p) =
                ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()))
        {
            self.source = p.to_string_lossy().into();
            self.target.clear();
        }
        let index = locate_index(Path::new(&self.client)).ok();
        let rows = self.rows(h)?;
        ui.horizontal(|ui| {
            icon(ui, ACCENT, 44.);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.label(R::new("Dozych").size(21.).strong().color(WHITE));
                ui.label(R::new("PHOENIX   /   MOD MANAGER").size(10.).color(ACCENT));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if button(ui, "+   Импорт мода", true)
                        && let Some(s) = pick(false)
                    {
                        self.source = s;
                        self.target.clear();
                    }
                    if button(ui, "Папка клиента", false)
                        && let Some(s) = pick(true)
                    {
                        self.client = s;
                        self.confirm = false;
                        self.delete = None;
                    }
                });
                ui.label(
                    R::new(if index.is_some() {
                        "●  Клиент найден"
                    } else {
                        "Выберите клиент"
                    })
                    .color(if index.is_some() { MINT } else { MUTED }),
                )
                .on_hover_text(&self.client);
            });
        });
        ui.add_space(12.);
        ui.separator();
        ui.add_space(10.);
        ui.horizontal(|ui| {
            ui.label(R::new("Мои моды").size(29.).strong().color(WHITE));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                Frame::new()
                    .fill(TILE)
                    .corner_radius(9)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.query)
                                .frame(Frame::new())
                                .desired_width(218.)
                                .hint_text("Поиск по названию или пакету"),
                        );
                    });
            });
        });
        let count = rows.iter().filter(|r| r.active).count();
        ui.horizontal(|ui| {
            for (active, title, n) in [
                (true, "Установленные", count),
                (false, "Доступные", rows.len() - count),
            ] {
                let selected = self.installed == active;
                let r = ui.add(
                    egui::Button::new(
                        R::new(format!("{title}    {n}"))
                            .size(15.)
                            .color(if selected { ACCENT } else { MUTED }),
                    )
                    .frame(false)
                    .min_size(vec2(135., 38.)),
                );
                if selected {
                    ui.painter().line_segment(
                        [r.rect.left_bottom(), r.rect.right_bottom()],
                        egui::Stroke::new(2., ACCENT),
                    );
                }
                if r.clicked() {
                    self.installed = active;
                    self.delete = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.job.is_some() {
                    ui.spinner();
                } else if ui.link("Обновить").clicked() {
                    self.refresh();
                }
                ui.colored_label(MUTED, &self.network);
            });
        });
        ui.add_space(6.);
        if !self.source.is_empty() {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    R::new(
                        Path::new(&self.source)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                    )
                    .color(WHITE),
                );
                if self.source.to_lowercase().ends_with(".gpk") {
                    ui.horizontal(|ui| {
                        ui.label("Целевой пакет");
                        ui.text_edit_singleline(&mut self.target);
                    });
                }
                ui.horizontal(|ui| {
                    if button(ui, "Добавить в библиотеку", true) {
                        let r = library::import(h, Path::new(&self.source), self.target.trim());
                        if r.is_ok() {
                            self.installed = false;
                            self.source.clear();
                            self.query.clear();
                        }
                        self.result(h, r.map(|_| ()), "Мод добавлен");
                    }
                    if button(ui, "Отмена", false) {
                        self.source.clear();
                    }
                });
            });
        }
        if !self.status.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ACCENT, &self.status);
                if ui.link("Скрыть").clicked() {
                    self.status.clear();
                }
            });
        }
        if self.confirm
            && let Some(i) = &index
        {
            ui.label("Восстановить индекс из копии? Все последующие изменения будут потеряны.");
            ui.horizontal(|ui| {
                if button(ui, "Восстановить", false) {
                    self.confirm = false;
                    self.result(
                        h,
                        dozych_mod_manager::backup::restore(h, i),
                        "Индекс восстановлен",
                    );
                }
                if button(ui, "Отмена", false) {
                    self.confirm = false;
                }
            });
        }
        let query = self.query.trim().to_lowercase();
        let visible: Vec<_> = rows
            .iter()
            .filter(|r| {
                r.active == self.installed
                    && (r.name.to_lowercase().contains(&query)
                        || r.target.to_lowercase().contains(&query))
            })
            .collect();
        let height = (ui.available_height() - 58.).max(95.);
        egui::ScrollArea::vertical()
            .id_salt(self.installed)
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if visible.is_empty() {
                    card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.add_space((height * 0.23).min(68.));
                            icon(ui, ACCENT, 60.);
                            ui.add_space(6.);
                            let (title, hint) = if !query.is_empty() {
                                (
                                    "Ничего не найдено",
                                    "Попробуйте другое название или идентификатор пакета.",
                                )
                            } else if self.installed {
                                (
                                    "Нет установленных модов",
                                    "Выберите мод во вкладке «Доступные».",
                                )
                            } else {
                                (
                                    "Добавьте первый мод",
                                    "Перетащите ZIP или GPK в окно или выберите «Импорт мода».",
                                )
                            };
                            ui.label(R::new(title).size(21.).strong().color(WHITE));
                            ui.colored_label(MUTED, hint);
                            if !query.is_empty() {
                                if button(ui, "Сбросить поиск", false) {
                                    self.query.clear();
                                }
                            } else if self.installed && button(ui, "К доступным модам", true)
                            {
                                self.installed = false;
                            }
                            ui.add_space(26.);
                        });
                    });
                }
                for row in visible {
                    ui.push_id((&row.name, &row.target, &row.dir), |ui| {
                        card().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let tex = row.dir.as_ref().and_then(|d| {
                                    let path = d.join("preview.png");
                                    self.previews
                                        .entry(path.clone())
                                        .or_insert_with(|| {
                                            crate::thumbnail(&path).ok().map(|img| {
                                                ui.ctx().load_texture(
                                                    path.to_string_lossy(),
                                                    img,
                                                    Default::default(),
                                                )
                                            })
                                        })
                                        .as_ref()
                                });
                                if let Some(t) = tex {
                                    ui.add(
                                        egui::Image::new(t)
                                            .fit_to_exact_size(vec2(80., 52.))
                                            .corner_radius(7),
                                    );
                                } else {
                                    icon(ui, if row.active { MINT } else { ACCENT }, 52.);
                                }
                                ui.allocate_ui(vec2(ui.available_width() - 265., 52.), |ui| {
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                R::new(&row.name).size(18.).strong().color(WHITE),
                                            )
                                            .truncate(),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                R::new(format!(
                                                    "{}    ·    v{}    ·    {}",
                                                    if row.active {
                                                        "Включён"
                                                    } else if row.remote.is_some() {
                                                        "GitHub"
                                                    } else {
                                                        "В библиотеке"
                                                    },
                                                    row.version,
                                                    row.target
                                                ))
                                                .color(if row.active { MINT } else { MUTED }),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&row.target);
                                    });
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add_enabled_ui(!busy && index.is_some(), |ui| {
                                        if let Some(dir) = &row.dir {
                                            if self.delete.as_ref() == Some(dir) {
                                                if button(ui, "Отмена", false) {
                                                    self.delete = None;
                                                }
                                                if button(ui, "Да, удалить", false)
                                                    && let Some(i) = &index
                                                {
                                                    self.result(
                                                        h,
                                                        installer::remove(i, dir),
                                                        "Мод удалён",
                                                    );
                                                    self.previews.remove(&dir.join("preview.png"));
                                                    self.delete = None;
                                                }
                                            } else {
                                                if button(ui, "Удалить", false) {
                                                    self.delete = Some(dir.clone());
                                                }
                                                if button(
                                                    ui,
                                                    if row.active {
                                                        "Отключить"
                                                    } else {
                                                        "Установить"
                                                    },
                                                    !row.active,
                                                ) && let Some(i) = &index
                                                {
                                                    let r = if row.active {
                                                        installer::disable(i, dir)
                                                    } else {
                                                        installer::enable(i, dir)
                                                    };
                                                    self.result(
                                                        h,
                                                        r,
                                                        if row.active {
                                                            "Мод отключён"
                                                        } else {
                                                            "Мод установлен"
                                                        },
                                                    );
                                                }
                                            }
                                        } else if self.job.is_none()
                                            && button(ui, "Скачать и установить", true)
                                            && let (Some(m), Some(i)) =
                                                (row.remote.clone(), index.clone())
                                        {
                                            let home = h.to_owned();
                                            self.downloading = true;
                                            self.status = "Скачивание и проверка мода…".into();
                                            self.job = Some(std::thread::spawn(move || {
                                                Job::Install(
                                                    remote::download(&home, &m).and_then(|dir| {
                                                        installer::enable(&i, &dir)
                                                    }),
                                                )
                                            }));
                                        }
                                    });
                                });
                            });
                        });
                    });
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            if index.is_some() && !busy && ui.link("Восстановить индекс").clicked()
            {
                self.confirm = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(MUTED, "Перетащите ZIP или GPK в окно");
            });
        });
        Ok(())
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        Frame::new().fill(DARK).inner_margin(24).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if let Some(p) = std::env::var_os("APPDATA") {
                let h = PathBuf::from(p).join("DozychModManager");
                if let Err(e) = self.panel(ui, &h) {
                    self.result(&h, Err(e), "");
                    ui.label(&self.status);
                }
            } else {
                ui.label("Нет доступа к папке приложения");
            }
        });
    }
}
