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
const WHITE: C = C::from_rgb(239, 246, 246);
const MUTED: C = C::from_rgb(164, 181, 190);
const ACCENT: C = C::from_rgb(102, 226, 191);
const MINT: C = C::from_rgb(111, 224, 190);
const DARK: C = C::from_rgb(12, 17, 21);
const TILE: C = C::from_rgb(24, 33, 38);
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
            C::from_rgb(34, 48, 55)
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
    id: String,
    author: String,
    description: String,
    size: u64,
    images: Vec<PathBuf>,
    catalog: Option<remote::Item>,
    name: String,
    version: String,
    target: String,
    dir: Option<PathBuf>,
    active: bool,
    remote: Option<remote::Item>,
}
enum Job {
    Export(io::Result<PathBuf>),
    Catalog(io::Result<Vec<remote::Item>>),
    Install(io::Result<()>),
}
struct Failure {
    title: &'static str,
    hint: &'static str,
    details: String,
}

impl Failure {
    fn new(e: &io::Error) -> Self {
        let (title, hint) = match e.raw_os_error() {
            Some(32 | 33) => ("Файл занят", "Закройте игру и другие программы, которые используют файл. Затем повторите операцию."),
            _ => match e.kind() {
                io::ErrorKind::PermissionDenied => ("Нет доступа к файлу", "Проверьте права на запись в папку клиента и библиотеку модов."),
                io::ErrorKind::NotFound => ("Файл или папка не найдены", "Проверьте путь к клиенту и наличие выбранного файла."),
                io::ErrorKind::AlreadyExists => ("Файл уже существует", "Выберите другую папку или проверьте, установлен ли этот мод."),
                io::ErrorKind::InvalidData => ("Неверный формат данных", "Проверьте целостность пакета и его совместимость с клиентом."),
                _ => ("Не удалось выполнить операцию", "Проверьте сообщение ниже перед повторной попыткой."),
            },
        };
        Self { title, hint, details: e.to_string() }
    }
}

fn summary<'a>(id: &str, item: Option<&'a remote::Item>, description: &'a str) -> &'a str {
    static BUNDLED: std::sync::LazyLock<Vec<remote::Item>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../mods/catalog.json")).unwrap_or_default()
    });
    item.map(|m| m.summary.trim()).filter(|s| !s.is_empty())
        .or_else(|| BUNDLED.iter().find(|m| m.id.eq_ignore_ascii_case(id))
            .map(|m| m.summary.trim()).filter(|s| !s.is_empty()))
        .or_else(|| description.lines().map(str::trim).find(|s| !s.is_empty()))
        .unwrap_or("Локальный мод без описания")
}

#[derive(Default)]
pub struct App {
    updater: crate::updater::Updater,
    client: String,
    selected: Option<String>,
    slide: usize,
    other_query: String,
    image_job: Option<(
        PathBuf,
        std::thread::JoinHandle<io::Result<egui::ColorImage>>,
    )>,
    target: String,
    source: String,
    status: String,
    failure: Option<Failure>,
    panel_error: Option<String>,
    query: String,
    checked_index: Option<(PathBuf, std::time::SystemTime, u64)>,
    retry_after: Option<std::time::Instant>,
    installed: bool,
    confirm: bool,
    contact: bool,
    repository: bool,
    export_status: String,
    copied: bool,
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
            selected: std::env::args_os()
                .find_map(|s| s.to_str()?.strip_prefix("--mod=").map(str::to_owned)),
            installed: std::env::args_os().any(|a| a == "--installed"),
            ..Default::default()
        };
        if let Ok(path) = std::env::var("DOZYCH_RESTART_CLIENT") {
            a.client = path;
        }
        a.updater.start();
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
                self.failure = Some(Failure::new(&e));
                String::new()
            }
        };
    }
    fn error_window(&mut self, ctx: &egui::Context) {
        let Some(f) = &self.failure else { return };
        let red = C::from_rgb(255, 139, 134);
        let modal = egui::Modal::new(egui::Id::unique("operation_error"))
            .frame(card().stroke(egui::Stroke::new(1., red)).inner_margin(24))
            .show(ctx, |ui| {
                ui.set_width(440.);
                ui.label(R::new("ОШИБКА").size(13.).strong().color(red));
                ui.add_space(4.);
                ui.label(R::new(f.title).size(23.).strong().color(WHITE));
                ui.add_space(6.);
                ui.label(R::new(f.hint).size(16.).color(WHITE));
                ui.add_space(10.);
                Frame::new().fill(DARK).corner_radius(6).inner_margin(12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().max_height(122.).show(ui, |ui| {
                        ui.add(egui::Label::new(R::new(&f.details).size(14.).color(MUTED)).wrap().selectable(true));
                    });
                });
                ui.add_space(14.);
                ui.horizontal(|ui| {
                    if button(ui, "Копировать детали", false) {
                        ctx.copy_text(format!("{}\n{}", f.title, f.details));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        button(ui, "Закрыть", true)
                    }).inner
                }).inner
            });
        if modal.inner || modal.should_close() {
            self.failure = None;
        }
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
                id: m.id.clone(),
                author: m.author,
                description: m.description,
                size: dir
                    .join("payload.gpk")
                    .metadata()
                    .map(|m| m.len())
                    .unwrap_or_default(),
                images: std::iter::once(dir.join("preview.png"))
                    .chain((1..=5).map(|i| dir.join(format!("screenshot{i}.png"))))
                    .filter(|p| p.is_file())
                    .collect(),
                catalog: self
                    .online
                    .iter()
                    .find(|item| item.id.eq_ignore_ascii_case(&m.id))
                    .cloned(),
                name: m.name,
                version: m.version,
                target: m.target_package,
                active: self.retry_after.is_none() && dir.join("backup.json").exists(),
                dir: Some(dir),
                remote: None,
            });
        }
        for m in &self.online {
            if !ids.contains(&m.id.to_lowercase()) {
                rows.push(Row {
                    id: m.id.clone(),
                    author: m.author.clone(),
                    description: m.description.clone(),
                    size: m.size,
                    images: vec![],
                    catalog: Some(m.clone()),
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
                    if !remote::verified(&list) && remote::verified(&self.online) {
                        self.network = format!("Нет связи с API · оставлен {}", remote::source(&self.online));
                    } else {
                        self.network = format!("GitHub · {} · {} модов", remote::source(&list), list.len());
                        self.online = list;
                    }
                }
                Job::Catalog(Err(_)) => self.network = if self.online.is_empty() { "Каталог недоступен".into() } else { "Ошибка обновления · старый каталог".into() },
                Job::Export(result) => {
                    self.downloading = false;
                    self.export_status = match result {
                        Ok(path) => format!("ZIP сохранён: {}", path.display()),
                        Err(e) => {
                            self.result(h, Err(e), "");
                            String::new()
                        }
                    };
                    self.status = self.export_status.clone();
                }
                Job::Install(r) => {
                    self.downloading = false;
                    self.switch(r.is_ok());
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
        // Recheck the selected client after a launcher patch, even when idle.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(3));
        if let Some(i) = index.as_ref() {
            let metadata = fs::metadata(i)?;
            let stamp = (i.clone(), metadata.modified()?, metadata.len());
            if !busy && self.checked_index.as_ref() != Some(&stamp)
                && self.retry_after.is_none_or(|t| std::time::Instant::now() >= t)
                && stamp.1.elapsed().is_ok_and(|age| age.as_secs() >= 3)
            {
                match installer::reconcile(h,i) {
                    Ok(n) => {
                        self.checked_index = Some(stamp);
                        self.retry_after = None;
                        if n>0 { self.status = format!("Восстановлены привязки GPK ({n}). Перезапустите игру."); }
                    }
                    Err(e) => {
                        self.checked_index = None;
                        if self.retry_after.is_none() { self.result(h, Err(e), ""); }
                        self.retry_after = Some(std::time::Instant::now()+std::time::Duration::from_secs(30));
                    }
                }
            }
            if self.retry_after.is_some() {
                ui.colored_label(egui::Color32::LIGHT_RED, "Привязки GPK не подтверждены. Повтор через 30 с.");
            }
        } else { self.checked_index=None; self.retry_after=None; }
        let previous = self.client.clone();
        let rows = self.rows(h)?;
        let count = rows.iter().filter(|r| r.in_tab(true)).count();
        let available = rows.iter().filter(|r| r.in_tab(false)).count();
        ui.horizontal(|ui| {
            ui.set_height(52.);
            logo(ui);
            ui.add_space(if ui.available_width() > 780. { 68. } else { 8. });
            for (active, title, n) in [
                (true, "Установленные", count),
                (false, "Доступные", available),
            ] {
                if !active {
                    ui.add_space(20.);
                }
                let chosen = active == self.installed;
                let r = ui.add(
                    egui::Button::new(
                        R::new(format!("{title}   {n}"))
                            .size(16.)
                            .strong()
                            .color(if chosen { ACCENT } else { MUTED }),
                    )
                    .frame(false)
                    .min_size(vec2(0., 48.)),
                );
                if chosen {
                    ui.painter().line_segment(
                        [r.rect.left_bottom(), r.rect.right_bottom()],
                        egui::Stroke::new(3., ACCENT),
                    );
                }
                if r.clicked() {
                    self.switch(active);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if button(ui, "Копии", false) && index.is_some() {
                        self.confirm = !self.confirm;
                    }
                    if button(ui, "Папка игры", false)
                        && let Some(s) = pick(true)
                    {
                        self.client = s;
                        self.confirm = false;
                        self.delete = None;
                        self.selected = None;
                        return;
                    }
                    if button(ui, "+  Импорт", false)
                        && let Some(s) = pick(false)
                    {
                        self.source = s;
                        self.target.clear();
                    }
                });
            });
        });
        ui.separator();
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
                            self.switch(false);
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
        if previous != self.client {
            return Ok(());
        }
        let detail = self.selected.is_some();
        if self.failure.is_none() && !self.contact && !self.repository && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close();
        }
        ui.horizontal(|ui| {
            if detail {
                if button(ui, "←  Назад", false) {
                    self.close();
                }
            } else {
                ui.label(
                    R::new(if self.installed {
                        "Установленные"
                    } else {
                        "Доступные"
                    })
                    .size(28.)
                    .strong()
                    .color(WHITE),
                );
            }
            ui.add_space(12.);
            if button(ui, "GitHub", false) {
                self.repository = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                Frame::new()
                    .fill(TILE)
                    .corner_radius(6)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.query)
                                .frame(Frame::new())
                                .desired_width(265.)
                                .hint_text(R::new("Поиск по названию или пакету").color(MUTED)),
                        );
                    });
            });
        });
        ui.add_space(8.);
        let query = self.query.trim().to_lowercase();
        let visible: Vec<_> = rows
            .iter()
            .filter(|r| {
                r.in_tab(self.installed)
                    && (r.name.to_lowercase().contains(&query)
                        || r.target.to_lowercase().contains(&query))
            })
            .collect();

        let height = (ui.available_height() - 54.).max(95.);
        if let Some(row) = rows
            .iter()
            .find(|r| r.in_tab(self.installed) && self.selected.as_ref() == Some(&r.id))
        {
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() * 0.29).clamp(212., 310.);
                ui.allocate_ui_with_layout(
                    vec2(width, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("left")
                            .max_height(height)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                if visible.is_empty() {
                                    ui.colored_label(MUTED, "Ничего не найдено");
                                }
                                for item in &visible {
                                    if item_link(ui, item, ui.available_width(), item.id == row.id)
                                    {
                                        self.select(item);
                                    }
                                }
                            });
                    },
                );
                ui.add_space(16.);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("details", &row.id))
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                self.gallery(ui, row, (height * 0.49).clamp(135., 250.));
                                ui.add_space(6.);
                                ui.add(
                                    egui::Label::new(
                                        R::new(&row.name).size(28.).strong().color(WHITE),
                                    )
                                    .wrap(),
                                );
                                let cat = row.catalog.as_ref();
                                let author = if row.author.is_empty() {
                                    cat.map(|c| c.author.as_str()).unwrap_or_default()
                                } else {
                                    &row.author
                                };
                                let desc = if row.description.is_empty() {
                                    cat.map(|c| c.description.as_str()).unwrap_or_default()
                                } else {
                                    &row.description
                                };
                                let author = if author.is_empty() {
                                    "не указан"
                                } else {
                                    author
                                };
                                ui.colored_label(
                                    MUTED,
                                    format!(
                                        "Версия {}    /    Автор {}    /    {}",
                                        if self.installed { &row.version } else { row.catalog.as_ref().map_or(&row.version, |m| &m.version) },
                                        author,
                                        row.origin()
                                    ),
                                );
                                ui.label(
                                    R::new(if desc.is_empty() {
                                        "Описание пока не добавлено."
                                    } else {
                                        desc
                                    })
                                    .size(16.)
                                    .color(WHITE),
                                );
                                ui.colored_label(MUTED, format!("Пакет    {}", row.target));
                                ui.add_space(8.);
                                ui.horizontal_wrapped(|ui| {
                                    self.actions(ui, h, index.as_deref(), row, false);
                                    if row.size != 0 {
                                        ui.colored_label(
                                            MUTED,
                                            format!(
                                                "{}  ·  {}",
                                                if row.remote.is_some() { "ZIP" } else { "GPK" },
                                                filesize(row.size)
                                            ),
                                        );
                                    }
                                });
                            });
                    },
                );
            });
        } else {
            if self.job.is_none() {
                self.selected = None;
            }
            egui::ScrollArea::vertical()
                .id_salt(("list", self.installed))
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let w = ui.available_width();
                    let name_w = w - if self.installed { 620. } else { 512. };
                    if visible.is_empty() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(40.);
                            icon(ui, ACCENT, 54.);
                            ui.label(
                                R::new(if !query.is_empty() {
                                    "Ничего не найдено"
                                } else if self.installed {
                                    "Нет установленных модов"
                                } else if self.job.is_some() {
                                    "Загрузка каталога…"
                                } else {
                                    "Нет доступных модов"
                                })
                                .size(22.)
                                .color(WHITE),
                            );
                            if !query.is_empty() {
                                if button(ui, "Сбросить поиск", false) {
                                    self.query.clear();
                                }
                            } else if self.installed {
                                if button(ui, "К доступным модам", true) {
                                    self.switch(false);
                                }
                            } else {
                                ui.colored_label(MUTED, "Добавьте ZIP или GPK через «Импорт».");
                            }
                        });
                        return;
                    }
                    ui.horizontal(|ui| {
                        cell(ui, "МОД", name_w, true);
                        cell(ui, "ВЕРСИЯ", 98., true);
                        cell(ui, "ИСТОЧНИК", 124., true);
                        cell(
                            ui,
                            if self.installed {
                                "УПРАВЛЕНИЕ"
                            } else {
                                "УСТАНОВКА"
                            },
                            180.,
                            true,
                        );
                    });
                    ui.separator();
                    for row in visible {
                        ui.push_id(&row.id, |ui| {
                            ui.horizontal(|ui| {
                                if item_link(ui, row, name_w, false) {
                                    self.select(row);
                                }
                                let version = if !self.installed {
                                    row.catalog.as_ref().map_or(row.version.as_str(), |m| m.version.as_str())
                                } else { &row.version };
                                cell(ui, version, 98., false);
                                cell(ui, row.origin(), 124., false);
                                self.actions(ui, h, index.as_deref(), row, true);
                            });
                            ui.separator();
                        });
                    }
                });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.colored_label(
                if index.is_some() { MINT } else { MUTED },
                if index.is_some() {
                    "●  Клиент найден"
                } else {
                    "Укажите папку игры"
                },
            );
            ui.separator();
            if ui.link(R::new("Написать автору").color(ACCENT)).clicked() {
                self.contact = true;
                self.copied = false;
            }
            ui.separator();
            self.updater.link(ui);
            ui.separator();
            let path_w = (ui.available_width() - 320.).max(20.);
            ui.allocate_ui_with_layout(
                vec2(path_w, 22.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(egui::Label::new(R::new(&self.client).color(MUTED)).truncate())
                        .on_hover_text(&self.client);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.job.is_some() {
                    ui.spinner();
                } else if ui.link("Обновить каталог").clicked() {
                    self.refresh();
                }
                ui.colored_label(MUTED, &self.network);
            });
        });
        if self.repository {
            self.repo_panel(ui, &rows);
        }
        if self.contact {
            let modal = egui::Modal::new(egui::Id::unique("author_contacts"))
                .frame(card().inner_margin(24))
                .show(ui.ctx(), |ui| {
                    ui.set_width(344.);
                    ui.label(R::new("Написать автору").size(23.).color(WHITE).strong());
                    ui.add_space(6.);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(R::new("Telegram").size(15.).color(MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.hyperlink_to(
                                R::new("t.me/dozych").size(16.).color(ACCENT),
                                "https://t.me/dozych",
                            );
                        });
                    });
                    ui.add_space(4.);
                    ui.horizontal(|ui| {
                        ui.label(R::new("Discord ID").size(15.).color(MUTED));
                        ui.label(R::new("doz.pw").color(WHITE).size(16.));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if button(
                                ui,
                                if self.copied {
                                    "Скопировано"
                                } else {
                                    "Копировать"
                                },
                                false,
                            ) {
                                ui.ctx().copy_text("doz.pw".to_string());
                                self.copied = true;
                            }
                        });
                    });
                    ui.separator();
                    ui.add_space(5.);
                    button(ui, "Закрыть", true)
                });
            if modal.inner || modal.should_close() {
                self.contact = false;
            }
        }
        Ok(())
    }
    fn export(&mut self, m: remote::Item) {
        if self.job.is_none()
            && let Some(folder) = pick(true)
        {
            self.downloading = true;
            self.export_status = format!("Скачивание {}.zip…", m.id);
            self.status = self.export_status.clone();
            self.job = Some(std::thread::spawn(move || {
                Job::Export(remote::save_zip(Path::new(&folder), &m))
            }));
        }
    }
    fn repo_panel(&mut self, ui: &mut Ui, rows: &[Row]) {
        let modal = egui::Modal::new(egui::Id::unique("mod_repository"))
            .frame(card().inner_margin(24))
            .show(ui.ctx(), |ui| {
                ui.set_width(620.);
                ui.label(R::new("Моды на GitHub").size(23.).color(WHITE).strong());
                ui.hyperlink_to(
                    "dozych / DozychModManager / mods",
                    "https://github.com/dozych/DozychModManager/tree/main/mods",
                );
                ui.label(R::new("Скачивание ZIP не меняет файлы игры.").color(MUTED));
                ui.separator();
                let mut save = None;
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        if self.online.is_empty() {
                            ui.label(&self.network);
                        }
                        for m in &self.online {
                            ui.push_id(&m.id, |ui| {
                                ui.horizontal(|ui| {
                                    let local = rows.iter().find(|r| {
                                        r.id.eq_ignore_ascii_case(&m.id) && r.dir.is_some()
                                    });
                                    ui.allocate_ui_with_layout(vec2(220., 42.), Layout::top_down(Align::Min), |ui| {
                                        ui.add(egui::Label::new(R::new(&m.name).color(WHITE)).truncate());
                                        let desc = summary(&m.id, Some(m), &m.description);
                                        ui.add(egui::Label::new(R::new(desc).size(13.).color(MUTED)).truncate())
                                            .on_hover_text(desc);
                                    });
                                    cell(ui, &m.version, 76., false);
                                    ui.colored_label(
                                        if local.is_some() { MINT } else { MUTED },
                                        match local {
                                            Some(r) if r.active => "Установлен",
                                            Some(_) => "В библиотеке",
                                            None => "Доступен",
                                        },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled_ui(self.job.is_none(), |ui| {
                                                button(ui, "Скачать ZIP", true)
                                            })
                                            .inner
                                        {
                                            save = Some(m.clone());
                                        }
                                    });
                                });
                            });
                            ui.separator();
                        }
                    });
                if let Some(item) = save {
                    self.export(item);
                }
                if !self.export_status.is_empty() {
                    ui.label(R::new(&self.export_status).color(ACCENT));
                }
                ui.horizontal(|ui| {
                    if self.job.is_none() {
                        if button(ui, "Обновить каталог", false) {
                            self.refresh();
                        }
                    } else {
                        ui.spinner();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        button(ui, "Закрыть", false)
                    })
                    .inner
                })
                .inner
            });
        if modal.inner || modal.should_close() {
            self.repository = false;
        }
    }
    fn close(&mut self) {
        self.selected = None;
        self.slide = 0;
        self.delete = None;
    }
    fn select(&mut self, r: &Row) {
        self.close();
        self.selected = Some(r.id.clone());
    }
    fn switch(&mut self, active: bool) {
        self.close();
        if active != self.installed {
            std::mem::swap(&mut self.other_query, &mut self.query);
            self.installed = active;
        }
    }
    fn actions(&mut self, ui: &mut Ui, h: &Path, index: Option<&Path>, row: &Row, list: bool) {
        if let (Some(m), Some(dir)) = (row.update_item(), row.dir.as_ref())
            && self.delete.as_ref() != Some(dir)
        {
            if ui.add_enabled_ui(self.job.is_none() && index.is_some(), |ui|
                button(ui, &format!("↑ Обновить до {}", m.version), true)).inner
                && let Some(i) = index
            {
                let (home, i, dir, m, version) = (h.to_owned(), i.to_owned(), dir.clone(), m.clone(), row.version.clone());
                self.downloading = true;
                self.status = "Проверка обновления…".into();
                self.job = Some(std::thread::spawn(move || {
                    Job::Install((|| {
                        let tmp = tempfile::tempdir_in(&home)?;
                        let staged = remote::download(tmp.path(), &m)?;
                        installer::update(&i, &dir, &staged, &version)
                    })())
                }));
            }
            if !self.installed || self.downloading { return; }
        }
        if !self.installed
            && row.active
            && let Some(item) = &row.catalog
        {
            ui.colored_label(MINT, "Установлен");
            if ui
                .add_enabled_ui(self.job.is_none(), |ui| button(ui, "Скачать ZIP", false))
                .inner
            {
                self.export(item.clone());
            }
            return;
        }
        ui.add_enabled_ui(!self.downloading && index.is_some(), |ui| {
            let Some(i) = index else {
                ui.colored_label(MUTED, "Нет клиента");
                return;
            };
            if let Some(dir) = &row.dir {
                if self.delete.as_ref() == Some(dir) {
                    if button(ui, "Да, удалить", false) {
                        let res = installer::remove(i, dir);
                        if res.is_ok() {
                            self.close();
                            self.previews.retain(|p, _| !p.starts_with(dir));
                        }
                        self.result(h, res, "Мод удалён");
                    }
                    if button(ui, "Отмена", false) {
                        self.delete = None;
                    }
                } else {
                    let toggle = if list && row.active {
                        let (r, response) =
                            ui.allocate_exact_size(vec2(48., 26.), egui::Sense::click());
                        ui.painter().rect_filled(
                            r,
                            13,
                            if response.hovered() { WHITE } else { ACCENT },
                        );
                        ui.painter()
                            .circle_filled(r.right_center() - vec2(13., 0.), 9., DARK);
                        response.on_hover_text("Отключить мод").clicked()
                    } else {
                        button(
                            ui,
                            if row.active {
                                "Отключить"
                            } else {
                                "Установить"
                            },
                            !row.active,
                        )
                    };
                    if toggle {
                        let result = if row.active {
                            installer::disable(i, dir)
                        } else {
                            installer::enable(i, dir)
                        };
                        if result.is_ok() {
                            self.close();
                        }
                        self.result(
                            h,
                            result,
                            if row.active {
                                "Мод отключён"
                            } else {
                                "Мод установлен"
                            },
                        );
                    }
                    if button(ui, "Удалить", false) {
                        self.delete = Some(dir.clone());
                    }
                }
            } else if self.job.is_none()
                && button(ui, "Скачать и установить", true)
                && let Some(m) = row.remote.clone()
            {
                let home = h.to_owned();
                let i = i.to_owned();
                self.downloading = true;
                self.status = "Скачивание и проверка мода…".into();
                self.job = Some(std::thread::spawn(move || {
                    Job::Install(
                        remote::download(&home, &m).and_then(|dir| installer::enable(&i, &dir)),
                    )
                }));
            }
        });
    }
    fn gallery(&mut self, ui: &mut Ui, r: &Row, height: f32) {
        if self
            .image_job
            .as_ref()
            .is_some_and(|(_, j)| j.is_finished())
        {
            let (key, j) = self.image_job.take().unwrap();
            let tex = j.join().ok().and_then(Result::ok).map(|img| {
                ui.ctx()
                    .load_texture(key.to_string_lossy(), img, Default::default())
            });
            self.previews.insert(key, tex);
        }
        let n = r.images.len() + r.catalog.as_ref().map_or(0, |m| m.screenshots as usize);
        self.slide = self.slide.min(n.saturating_sub(1));
        let key = if let Some(path) = r.images.get(self.slide) {
            self.previews.entry(path.clone()).or_insert_with(|| {
                crate::thumbnail(path).ok().map(|img| {
                    ui.ctx()
                        .load_texture(path.to_string_lossy(), img, Default::default())
                })
            });
            path.clone()
        } else {
            let number = self.slide + 1 - r.images.len();
            let k = PathBuf::from(format!("catalog/{}-{number}.png", r.id));
            if n > 0 && !self.previews.contains_key(&k) && self.image_job.is_none() {
                let id = r.catalog.as_ref().unwrap().id.clone();
                self.image_job = Some((
                    k.clone(),
                    std::thread::spawn(move || remote::screenshot(&id, number)),
                ));
            }
            k
        };
        if self.image_job.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 7, TILE);
        if let Some(Some(tex)) = self.previews.get(&key) {
            let s = tex.size_vec2();
            let scale = (rect.width() / s.x).min(rect.height() / s.y);
            p.image(
                tex.id(),
                egui::Rect::from_center_size(rect.center(), s * scale),
                egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
                WHITE,
            );
        } else if r.id == "ChargeBarDozych" && n == 0 {
            p.rect_filled(rect, 7, C::from_rgb(46, 29, 33));
            let c = rect.center();
            for rad in [65., 74., 111., 154., 202., 250.] {
                p.circle_stroke(c, rad, egui::Stroke::new(1., C::from_rgb(98, 58, 51)));
            }
            let w = rect.width() * 0.32;
            for side in [-1., 1.] {
                let point = |x: f32, y: f32| c + vec2(x * w * side, y * height);
                for j in 0..3 {
                    let y = j as f32 * 0.095;
                    p.add(egui::Shape::convex_polygon(
                        vec![
                            point(0., -0.16 + y),
                            point(1.34 - y * 2., -0.37 + y * 2.7),
                            point(0.90 - y, -0.05 + y * 1.35),
                            point(0., 0.02 + y),
                        ],
                        C::from_rgb(139 - j * 12, 64 - j * 5, 46),
                        egui::Stroke::NONE,
                    ));
                }
            }
            let bar = egui::Rect::from_center_size(c, vec2(w * 2. + 10., 34.));
            p.rect_filled(bar, 3, DARK);
            p.rect_stroke(
                bar,
                3,
                egui::Stroke::new(1., C::from_rgb(255, 195, 129)),
                egui::StrokeKind::Inside,
            );
            for j in 0..24 {
                let x = c.x - w + j as f32 * w / 12.;
                let y = c.y;
                p.add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(x + 4., y - 10.),
                        egui::pos2(x + w / 12. - 1., y - 10.),
                        egui::pos2(x + w / 12. - 5., y + 10.),
                        egui::pos2(x, y + 10.),
                    ],
                    if j < 14 {
                        C::from_rgb(224, 111, 59)
                    } else if j < 18 {
                        C::from_rgb(255, 204, 120)
                    } else {
                        C::from_rgb(90, 68, 66)
                    },
                    egui::Stroke::NONE,
                ));
            }
            p.text(
                rect.left_bottom() + vec2(12., -10.),
                egui::Align2::LEFT_BOTTOM,
                "Эскиз шкалы",
                egui::FontId::proportional(13.),
                WHITE,
            );
        } else {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if n == 0 {
                    "Превью не добавлено"
                } else if self.image_job.is_some() {
                    "Загрузка…"
                } else {
                    "Не удалось загрузить превью"
                },
                egui::FontId::proportional(16.),
                MUTED,
            );
        }
        if n > 1 {
            ui.horizontal(|ui| {
                if button(ui, "Назад по галерее", false) {
                    self.slide = (self.slide + n - 1) % n;
                }
                ui.label(format!("{} / {}", self.slide + 1, n));
                if button(ui, "Следующий снимок", false) {
                    self.slide = (self.slide + 1) % n;
                }
            });
        }
    }
}
fn filesize(n: u64) -> String {
    if n >= 1048576 {
        format!("{:.1} МБ", n as f64 / 1048576.)
    } else {
        format!("{} КБ", n.div_ceil(1024))
    }
}
fn newer(remote: &str, local: &str) -> bool {
    fn parts(s: &str) -> Option<Vec<u64>> {
        let mut v = s.trim_start_matches('v').split('.').map(|x| x.parse().ok()).collect::<Option<Vec<u64>>>()?;
        while v.last() == Some(&0) { v.pop(); }
        Some(v)
    }
    matches!((parts(remote),parts(local)), (Some(a),Some(b)) if a>b)
}
#[test]
fn catalog_versions() {
    assert!(newer("0.1.1","0.1.0"));
    assert!(newer("0.1.4","0.1.2"));
    assert!(!newer("0.1.4","0.1.4"));
    assert!(newer("1.10.0","1.9.9"));
    assert!(!newer("1.0","1"));
    assert!(!newer("1.2","1.10"));
}
impl Row {
    fn update_item(&self) -> Option<&remote::Item> {
        self.catalog.as_ref().filter(|m| self.dir.is_some() && self.id == m.id && installer::compatible_target(&self.id, &self.target, &m.target_package) && newer(&m.version, &self.version))
    }
    fn in_tab(&self, installed: bool) -> bool {
        if installed {
            self.active
        } else {
            !self.active || self.catalog.is_some()
        }
    }
    fn origin(&self) -> &str {
        if self.catalog.is_some() {
            "GitHub"
        } else {
            "Локально"
        }
    }
}
fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(176., 46.), egui::Sense::hover());
    let p = ui.painter();
    let poly = |ps: &[(f32, f32)], color| {
        p.add(egui::Shape::convex_polygon(
            ps.iter().map(|(x, y)| r.min + vec2(*x, *y)).collect(),
            color,
            egui::Stroke::NONE,
        ));
    };
    poly(&[(0., 3.), (30., 3.), (26., 13.), (8., 13.)], ACCENT);
    poly(&[(29., 3.), (46., 19.), (32., 20.), (25., 13.)], ACCENT);
    poly(&[(46., 19.), (26., 43.), (21., 33.), (32., 19.)], ACCENT);
    poly(&[(8., 33.), (23., 33.), (27., 43.), (0., 43.)], ACCENT);
    poly(&[(0., 18.), (20., 18.), (13., 27.), (0., 27.)], WHITE);
    p.text(
        r.min + vec2(59., 0.),
        egui::Align2::LEFT_TOP,
        "DOZYCH",
        egui::FontId::proportional(21.),
        WHITE,
    );
    p.text(
        r.min + vec2(60., 27.),
        egui::Align2::LEFT_TOP,
        "MOD MANAGER",
        egui::FontId::proportional(12.),
        MUTED,
    );
}
fn cell(ui: &mut Ui, text: &str, w: f32, head: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 24.), egui::Sense::hover());
    ui.painter_at(r).text(
        r.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(if head { 12. } else { 15. }),
        if head { MUTED } else { WHITE },
    );
}
fn item_link(ui: &mut Ui, r: &Row, w: f32, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(w, 69.), egui::Sense::click());
    let p = ui.painter_at(rect);
    if selected || response.hovered() || response.has_focus() {
        p.rect_filled(
            rect,
            6,
            if selected {
                C::from_rgb(23, 56, 49)
            } else {
                TILE
            },
        );
    }
    let c = rect.left_center() + vec2(29., 0.);
    p.rect_filled(
        egui::Rect::from_center_size(c, vec2(42., 42.)),
        8,
        C::from_rgb(24, 52, 48),
    );
    if r.id == "ChargeBarDozych" {
        let pts = [
            (2., -13.),
            (-9., 2.),
            (0., 2.),
            (-2., 13.),
            (9., -3.),
            (1., -3.),
            (2., -13.),
        ];
        p.add(egui::Shape::line(
            pts.iter().map(|(x, y)| c + vec2(*x, *y)).collect(),
            egui::Stroke::new(1.7, ACCENT),
        ));
    } else {
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            r.name.chars().next().unwrap_or('?'),
            egui::FontId::proportional(20.),
            ACCENT,
        );
    }
    p.text(
        c + vec2(34., -11.),
        egui::Align2::LEFT_CENTER,
        &r.name,
        egui::FontId::proportional(17.),
        if selected || response.hovered() {
            ACCENT
        } else {
            WHITE
        },
    );
    let desc = summary(&r.id, r.catalog.as_ref(), &r.description);
    let mut job = egui::text::LayoutJob::simple_singleline(
        desc.to_owned(), egui::FontId::proportional(13.), MUTED,
    );
    job.wrap.max_width = (w - 68.).max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = p.layout_job(job);
    p.galley(c + vec2(34., 12. - text.size().y / 2.), text, MUTED);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{}\n{}", r.name, desc))
        .clicked()
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.updater.tick(ui.ctx());
        if self.updater.installing() && ui.input(|i| i.viewport().close_requested()) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        Frame::new().fill(DARK).inner_margin(24).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if let Some(p) = std::env::var_os("APPDATA") {
                let h = PathBuf::from(p).join("DozychModManager");
                match self.panel(ui, &h) {
                    Ok(()) => self.panel_error = None,
                    Err(e) => {
                        let message = e.to_string();
                        if self.panel_error.as_ref() != Some(&message)
                            || button(ui, "Показать ошибку загрузки библиотеки", false)
                        {
                            self.panel_error = Some(message);
                            self.result(&h, Err(e), "");
                        }
                    }
                }
            } else {
                ui.label("Нет доступа к папке приложения");
            }
        });
        self.updater
            .show(ui.ctx(), &self.client, self.installed, self.downloading);
        self.error_window(ui.ctx());
    }
}
#[test]
fn browse_and_manage() -> io::Result<()> {
    use egui::{Event, Modifiers, PointerButton, Pos2};
    let tmp = tempfile::tempdir()?;
    let h = tmp.path().to_owned();
    let cooked = h.join("CookedPC");
    fs::create_dir(&cooked)?;
    let index = cooked.join("CompositePackageMapper.dat");
    dozych_mod_manager::mapper::encrypt_mapper(&index, b"A?X,X,0,2,|Y,Y,2,4,|!")?;
    let base = fs::read(&index)?;
    for (name, key, b) in [("Alpha", "X", 1), ("Beta", "Y", 2)] {
        let p = h.join(format!("{name}.gpk"));
        fs::write(&p, [193, 131, 42, 158, b])?;
        library::import(&h, &p, key)?;
    }
    let ctx = egui::Context::default();
    let mut a = App {
        client: h.to_string_lossy().into(),
        ..Default::default()
    };
    let frame = |a: &mut App, events: Vec<Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(980., 690.))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |ui| a.panel(ui, &h).unwrap())
    };
    let click = |a: &mut App, label: &str| {
        let _ = frame(a, vec![]);
        let out = frame(a, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect(label);
        println!("Click {label} {pos:?}");
        for pressed in [true, false] {
            let _ = frame(
                a,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::default(),
                    },
                ],
            );
        }
    };
    click(&mut a, "GitHub");
    assert!(a.repository);
    click(&mut a, "Закрыть");
    assert!(!a.repository);
    click(&mut a, "Написать автору");
    assert!(a.contact);
    click(&mut a, "Копировать");
    assert!(a.copied);
    click(&mut a, "Закрыть");
    assert!(!a.contact);
    click(&mut a, "Alpha");
    assert!(a.selected.is_some());
    let first = a.selected.clone();
    click(&mut a, "Beta");
    assert_ne!(a.selected, first);
    a.query = "Bet".into();
    click(&mut a, "←  Назад");
    assert!(a.selected.is_none());
    assert_eq!(a.query, "Bet");
    click(&mut a, "Beta");
    click(&mut a, "Установить");
    assert!(fs::read(&index)? != base);
    let beta = a.rows(&h)?.into_iter().find(|r| r.active).unwrap();
    let mut online: remote::Item = serde_json::from_value(
        serde_json::json!({"id":beta.id.to_uppercase(),"name":"Beta","version":"2","target_package":"Y","sha256":"0".repeat(64)}),
    )?;
    a.online.push(online.clone());
    online.id = "third".into();
    online.name = "Gamma".into();
    a.online.push(online);
    let rows = a.rows(&h)?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().filter(|r| r.in_tab(false)).count(), 3);
    assert_eq!(rows.iter().filter(|r| r.in_tab(true)).count(), 1);
    click(&mut a, "Доступные   3");
    click(&mut a, "Beta");
    let output = frame(&mut a, vec![]);
    let has = |label: &str| {
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==label))
    };
    assert!(has("Установлен") && has("Скачать ZIP") && !has("Установить"));
    click(&mut a, "Установленные   1");
    assert!(a.installed && a.query.is_empty() && a.selected.is_none());
    a.online[0].id = beta.id.clone();
    a.online[0].version = "2.0.0".into();
    let has_update = |out: &egui::FullOutput| out.shapes.iter().any(|s|
        matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "↑ Обновить до 2.0.0"));
    let _ = frame(&mut a, vec![]);
    assert!(has_update(&frame(&mut a, vec![])));
    a.online[0].version = beta.version.clone();
    assert!(!has_update(&frame(&mut a, vec![])));
    click(&mut a, "Beta");
    click(&mut a, "Отключить");
    assert_eq!(fs::read(index)?, base);
    click(&mut a, "Доступные   3");
    assert_eq!(a.query, "Bet");
    Ok(())
}

#[test]
fn modal_and_catalog_summaries() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::default();
    let ctx = egui::Context::default();
    for (code, title) in [(5, "Нет доступа к файлу"), (32, "Файл занят")] {
        app.result(dir.path(), Err(io::Error::from_raw_os_error(code)), "");
        assert!(app.status.is_empty());
        assert_eq!(app.failure.as_ref().unwrap().title, title);
        let _ = ctx.run_ui(Default::default(), |ui| app.error_window(ui.ctx()));
        let frame = ctx.run_ui(Default::default(), |ui| app.error_window(ui.ctx()));
        for label in [title, "Закрыть", "Копировать детали"] {
            assert!(frame.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label)), "{label}");
        }
    }
    let items: Vec<remote::Item> = serde_json::from_str(include_str!("../../mods/catalog.json")).unwrap();
    for item in items {
        assert!(!item.summary.trim().is_empty());
        assert_eq!(item.summary.lines().count(), 1);
        assert_eq!(summary(&item.id, None, ""), item.summary);
    }
    assert_eq!(summary("custom", None, "Первая\nВторая"), "Первая");
}
