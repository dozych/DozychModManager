#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::{env, path::{Path, PathBuf}};

mod app;
mod remote;
mod updater;
mod catalog;
use catalog::*;
use dozych_mod_manager::{Library, locate_index};
use eframe::egui::{self, Color32, RichText};

const BACKGROUND: Color32 = Color32::from_rgb(25, 26, 36);
const SURFACE: Color32 = Color32::from_rgb(36, 38, 51);
const BORDER: Color32 = Color32::from_rgb(57, 59, 77);
const LAVENDER: Color32 = Color32::from_rgb(203, 185, 241);
const MINT: Color32 = Color32::from_rgb(164, 213, 192);
const MUTED: Color32 = Color32::from_rgb(175, 177, 197);

struct Manager {
 loose:bool, previews:std::collections::HashMap<PathBuf,egui::TextureHandle>,profiles:Profiles, query:String, filter:String, new_name:String, infos:Vec<Info>, hash:String, confirm:bool, readonly:bool,
    client: String,
    index: Option<PathBuf>,
    library: Result<Library, String>,
    packages: Vec<PathBuf>,
    import_path: String,
    status: String,
    launcher: Option<PathBuf>,
}

impl Manager {
    fn new() -> Self {
        let library = env::var_os("LOCALAPPDATA")
            .ok_or_else(|| "Переменная LOCALAPPDATA недоступна".to_owned())
            .and_then(|path| Library::open(PathBuf::from(path)
                .join("DozychModManager").join("library")).map_err(|err| err.to_string()));
        let loaded=std::fs::read(home().join("profiles.json")).and_then(|b|Ok(serde_json::from_slice::<Profiles>(&b)?));
let readonly=loaded.as_ref().is_err_and(|e|e.kind()!=std::io::ErrorKind::NotFound);
let mut profiles=loaded.unwrap_or_default();
if profiles.active.is_empty(){profiles.active="Основной".into()}
profiles.sets.entry(profiles.active.clone()).or_default();
let mut app = Self {loose:false,previews:Default::default(),profiles,readonly,query:String::new(),filter:"Все".into(),new_name:String::new(),infos:vec![],hash:String::new(),confirm:false,
            client: r"F:\Phoenix-Launcher".into(),
            index: None,
            library,
            packages: Vec::new(),
            import_path: String::new(),
            status: String::new(),
            launcher: None,
        };
        app.check_client();
        app.refresh();
        app
    }

    fn check_client(&mut self) {
        self.loose=false;self.hash.clear();self.confirm=false;self.index = None;
        self.launcher = None;
        match locate_index(Path::new(self.client.trim())) {
            Ok(index) => {
                self.index = Some(index);
                let path = Path::new(self.client.trim()).join("Phoenix-Launcher.exe");
                self.launcher = path.is_file().then_some(path);
                self.status.clear();
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    fn refresh(&mut self) {
        let result = self.library.as_ref().map_err(Clone::clone)
            .and_then(|library| library.packages().map_err(|err| err.to_string()));
        match result {
            Ok(packages) => { self.previews.clear();self.infos=packages.iter().map(|p|inspect(p).unwrap_or_else(|e|Info{kind:"Ошибка",title:e.to_string(),..Default::default()})).collect();self.packages = packages },
            Err(error) => self.status = error,
        }
    }

    fn import(&mut self, path: &Path) -> Result<(), String> {
        let library = self.library.as_ref().map_err(Clone::clone)?;
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
            library.import_zip(path)
        } else {
            library.import_gpk(path)
        }.map_err(|err| err.to_string())
    }
}

fn card() -> egui::Frame {
    egui::Frame::new().fill(SURFACE).stroke(egui::Stroke::new(1.0, BORDER))
        .inner_margin(16).corner_radius(12)
}

fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(BACKGROUND).strong()).fill(LAVENDER)
}

impl eframe::App for Manager {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::new().fill(BACKGROUND).inner_margin(24).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui,|ui|self.dashboard(ui));
        });
    }
}

impl Manager {
    fn dashboard(&mut self, ui: &mut egui::Ui) {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Dozych TERA").size(30.0).strong().color(LAVENDER));
        ui.label(RichText::new("Менеджер модификаций").size(15.0).color(MUTED));
        ui.add_space(14.0);
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Игровой клиент").strong());
                if self.index.is_some() {
                    ui.label(RichText::new("● Индекс найден").color(MINT));
                }
            });
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 230.0).max(100.0);
                if ui.add(egui::TextEdit::singleline(&mut self.client).desired_width(width)).changed() {
                    self.loose=false;self.hash.clear();self.confirm=false;self.index = None;
                    self.launcher = None;
                }
                if ui.button("Проверить").clicked() {
                    self.check_client();
                    self.refresh();
                }
                if ui.add_enabled(self.launcher.is_some(), primary("Запустить Phoenix")).clicked() {
                    if let Some(launcher) = &self.launcher {
                        let result = std::process::Command::new(launcher)
                            .current_dir(Path::new(self.client.trim())).spawn();
                        if let Err(error) = result {
                            self.status = error.to_string();
                        }
                    }
                }
            });
        });
        ui.add_space(12.0);
        let mut files: Vec<_> = ui.input(|input| {
            input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect()
        });
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Импорт модификаций").strong());
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 95.0).max(100.0);
                ui.add(egui::TextEdit::singleline(&mut self.import_path).desired_width(width)
                    .hint_text("Перетащите GPK или ZIP сюда либо укажите путь"));
                if ui.add_enabled(!self.import_path.trim().is_empty(), primary("Импорт")).clicked() {
                    files.push(PathBuf::from(self.import_path.trim()));
                }
            });
        });
        if !files.is_empty() {
            let mut messages = Vec::new();
            for path in files {
                let result = self.import(&path);
                messages.push(format!("{} · {}", path.display(),
                    result.err().unwrap_or_else(|| "добавлен в библиотеку".into())));
            }
            self.log(messages.join(" • "));self.status = messages.join("\n");
            self.refresh();
        }
        ui.add_space(12.0);
if let Some(index)=self.index.clone(){
 ui.horizontal_wrapped(|ui|{
 let verify=ui.button("Проверить SHA-256 и сохранить копию").clicked();
 let mut restore=false;
 if !self.hash.is_empty(){
 ui.monospace(&self.hash[..12]).on_hover_text(&self.hash);
 if ui.button("Вернуть первую копию…").clicked(){self.confirm=true}
 }
 if self.confirm{
 ui.label("Закройте игру. Старая копия может не подойти после обновления.");
 restore=ui.button("Заменить индекс").clicked();
 if ui.button("Отмена").clicked(){self.confirm=false}
 }
 if verify||restore{
 self.confirm=false;
 match snapshot(&index,&home().join("backups"),restore.then_some(self.hash.as_str())){
 Ok((s,h))=>{self.hash=h;self.status=s},
 Err(e)=>{self.hash.clear();self.status=e.to_string()}
 }
 self.log(format!("{} · {} · {}",index.display(),self.status,self.hash));
 }
 });
}
if !self.status.is_empty(){ui.colored_label(MINT,&self.status);}
ui.separator();
ui.heading(format!("Библиотека · {}",self.packages.len()));
ui.colored_label(MUTED,"Профили хранят выбор модов. Установка в Phoenix x64 недоступна.");
if self.readonly{ui.colored_label(Color32::LIGHT_RED,"Ошибка profiles.json. Изменения профилей не сохраняются.");}
if self.index.is_some() && self.launcher.is_none(){ui.checkbox(&mut self.loose,"Клиент поддерживает _Mods · показать установку отдельных GPK");}
let mut change=None;
ui.horizontal_wrapped(|ui|{
 ui.label("Профиль");
 let prev=self.profiles.active.clone();
 egui::ComboBox::from_id_salt("profiles").selected_text(&prev).show_ui(ui,|ui|{
 for name in self.profiles.sets.keys(){ui.selectable_value(&mut self.profiles.active,name.clone(),name);}
 });
 if self.profiles.active!=prev{change=Some("Выбран профиль".to_string())}
 ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("Новый профиль").desired_width(140.));
 if ui.add_enabled(!self.new_name.trim().is_empty()&&!self.profiles.sets.contains_key(self.new_name.trim()),egui::Button::new("Создать")).clicked(){
 self.profiles.active=self.new_name.trim().into();self.new_name.clear();change=Some("Создан профиль".into())
 }
});
let set=self.profiles.sets.entry(self.profiles.active.clone()).or_default();
ui.horizontal_wrapped(|ui|{
 ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Название, автор, объект").desired_width(210.));
 for k in ["Все","TMM","GPK","ZIP","Ошибка","Выбраны"]{ui.selectable_value(&mut self.filter,k.to_string(),k);}
});
let q=self.query.to_lowercase();
let visible:Vec<_>=self.packages.iter().zip(&self.infos).filter(|(p,i)|{
 (self.filter=="Все"||self.filter==i.kind||self.filter=="Выбраны"&&set.contains(*p)) &&
 (q.is_empty()||p.file_name().unwrap_or_default().to_string_lossy().to_lowercase().contains(&q)||i.title.to_lowercase().contains(&q)||i.targets.iter().any(|x|x.to_lowercase().contains(&q)))
}).collect();
ui.horizontal_wrapped(|ui|{
 ui.label(format!("Показано {} · В профиле {}",visible.len(),self.packages.iter().filter(|p|set.contains(*p)).count()));
 for (label,on) in [("Выбрать видимые",true),("Снять выбор",false)]{
 if ui.button(label).clicked(){
 for &(p,i) in &visible{if on{if i.kind!="Ошибка"{set.insert(p.clone());}}else{set.remove(p);}}
 change=Some(label.into())
 }
 }
});
let mut counts=std::collections::HashMap::new();
for (p,i) in self.packages.iter().zip(&self.infos){
 if set.contains(p){for t in &i.targets{*counts.entry(t.to_lowercase()).or_insert(0)+=1;}}
}
let conflicts=counts.values().filter(|v|**v>1).count();
if conflicts>0{ui.colored_label(Color32::LIGHT_RED,format!("Повторяющихся объектов в профиле · {conflicts}"));}
ui.collapsing("Журнал операций",|ui|{for s in &self.profiles.history{ui.label(s);}});
for (p,i) in visible{
 let name=p.file_name().unwrap_or_default().to_string_lossy();
 card().inner_margin(10).show(ui,|ui|{
 ui.set_width(ui.available_width());
 ui.horizontal_wrapped(|ui|{
 let mut selected=set.contains(p);
 if ui.add_enabled(selected||i.kind!="Ошибка",egui::Checkbox::new(&mut selected,name.as_ref())).changed(){
 if selected{set.insert(p.clone());}else{set.remove(p);}
 change=Some(format!("{} · {name}",if selected{"Добавлен"}else{"Исключён"}))
 }
 ui.colored_label(LAVENDER,i.kind);ui.label(&i.title);
 });
 if self.loose && i.kind=="GPK" && i.targets.is_empty(){
 use dozych_mod_manager::{LooseState as S,LooseAction as A};
 if let (Ok(lib),Some(idx))=(&self.library,&self.index){
 ui.horizontal_wrapped(|ui|{
 let mut action=None;
 match lib.loose_state(idx,p){
 Ok(S::Conflict)=>{ui.colored_label(Color32::LIGHT_RED,"Занято другим файлом");}
 Ok(s)=>{
 if s==S::Enabled{if ui.button("Отключить").clicked(){action=Some(("Отключение",A::Disable))}}
 else if ui.button(if s==S::Disabled{"Включить"}else{"Установить в _Mods"}).clicked(){action=Some(("Установка",A::Enable))}
 if s!=S::Available && ui.button("Удалить из клиента").clicked(){action=Some(("Удаление",A::Rollback))}
 }
 Err(e)=>{ui.label(e.to_string());}
 }
 if let Some((verb,a))=action{
 self.status=format!("{verb} · {name} · {}",lib.change_loose(idx,p,a).err().map(|e|e.to_string()).unwrap_or("Готово".into()));
 change=Some(self.status.clone());
 }
 });
 }
 }
 let preview=p.with_extension("png");
 if preview.is_file(){
 ui.push_id(&preview,|ui|{ui.collapsing("Превью PNG",|ui|{
 if !self.previews.contains_key(&preview){
 match thumbnail(&preview){
 Ok(img)=>{self.previews.insert(preview.clone(),ui.ctx().load_texture(name.as_ref(),img,Default::default()));}
 Err(e)=>{ui.label(e.to_string());}
 }
 }
 if let Some(tex)=self.previews.get(&preview){ui.image(tex);}
 });});
 }
 if i.targets.is_empty(){ui.colored_label(MUTED,"Нет данных для проверки конфликтов");}
 else{
 ui.push_id(p,|ui|{ui.collapsing(format!("Объекты · {}",i.targets.len()),|ui|{
 for t in &i.targets{if set.contains(p)&&counts.get(&t.to_lowercase()).copied().unwrap_or_default()>1{ui.colored_label(Color32::LIGHT_RED,format!("Конфликт · {t}"));}else{ui.label(t);}}
 });});
 }
 });
 ui.add_space(5.);
}
if let Some(s)=change{self.log(format!("{} · {s}",self.profiles.active))}
}
fn log(&mut self,s:String){
 if !self.readonly{if let Err(e)=self.profiles.save(s){self.status=format!("Ошибка сохранения · {e}")}}
}
}
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon({
            let img = image::load_from_memory(include_bytes!("../assets/Dozych.png"))
                .expect("embedded Dozych icon").into_rgba8();
            egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
        }).with_inner_size([1160.0, 720.0])
            .with_min_inner_size([880.0, 570.0]),
        ..Default::default()
    };
    eframe::run_native("Dozych Mod Manager", options, Box::new(|cc| {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = SURFACE;
        visuals.extreme_bg_color = BACKGROUND;
        visuals.widgets.inactive.bg_fill = BORDER;
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(47, 70, 72);
        visuals.selection.bg_fill = Color32::from_rgb(26, 96, 83);
        visuals.hyperlink_color=Color32::from_rgb(102,226,191);
        cc.egui_ctx.set_visuals(visuals);
        cc.egui_ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(10.0, 5.0);
        });
        if let Some(windows) = env::var_os("WINDIR") {
            if let Ok(bytes) = std::fs::read(PathBuf::from(windows).join("Fonts/segoeui.ttf")) {
                let mut fonts = egui::FontDefinitions::default();
                fonts.font_data.insert("Segoe UI".into(), egui::FontData::from_owned(bytes).into());
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "Segoe UI".into());
                cc.egui_ctx.set_fonts(fonts);
            }
        }
        if env::args_os().any(|v|v=="--legacy"){Ok(Box::new(Manager::new()))}else{Ok(Box::new(app::App::new()))}
    }))
}


fn thumbnail(p:&Path)->Result<egui::ColorImage,Box<dyn std::error::Error>>{
 let mut reader=image::ImageReader::open(p)?;
 let mut limits=image::Limits::default();
 limits.max_image_width=Some(4096);
 limits.max_image_height=Some(4096);
 limits.max_alloc=Some(64*1024*1024);
 reader.limits(limits);
 let pixels=reader.decode()?.thumbnail(1200,680).to_rgba8();
 Ok(egui::ColorImage::from_rgba_unmultiplied([pixels.width() as usize,pixels.height() as usize],pixels.as_raw()))
}
