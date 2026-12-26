#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod icon;
mod winstate;
mod library;
mod nexus;
mod ui;
mod save;
mod cosmetics;
mod enhancements;
mod updater;

use eframe::egui::{self, vec2, Align, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Ui};
use library::{InstalledMod, Library};
use nexus::{NexusFile, NexusMod, NexusUser};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use ui::*;

const APP_NAME: &str = "DRG: RG Mod Manager";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const IPC_PORT: u16 = 47813;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Page {
    SaveEditor,
    /// The game's own run history, read from the save.
    Runs,
    /// A wiki page shown inside the app (address in wiki_url).
    WikiView,
    /// A wiki page in short, read through the wiki's API (title in wiki_title).
    WikiArticle,
    Wiki,
    Library,
    Store,
    Detail(u32),
    Downloads,
    AddMods,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum LibTab {
    All,
    Active,
    Inactive,
    Updates,
    Outdated,
}

#[derive(Clone, Copy, PartialEq)]
enum LibSort {
    Order,
    Name,
    Recent,
}

#[derive(Clone, Copy, PartialEq)]
enum StoreSort {
    Endorsements,
    Downloads,
    Updated,
    Newest,
    Name,
}

enum Msg {
    Store(Result<Vec<NexusMod>, String>),
    Thumb(String, Option<egui::ColorImage>),
    Detail(u32, Result<(String, Vec<NexusFile>), String>),
    User(Result<NexusUser, String>),
    DlProgress(u64, u64, u64),
    DlDone(u64, Result<PathBuf, String>),
    Ipc(String),
    Wiki(Result<nexus::WikiIndex, String>),
    WikiArticle(String, Result<nexus::WikiArticle, String>),
    /// A mouse side button pressed inside the browser view (true: back).
    Nav(bool),
    Patch(Result<nexus::GamePatch, String>),
    Files(Result<HashMap<u32, Vec<NexusFile>>, String>),
    AppUpdate(Result<Option<velopack::UpdateInfo>, String>),
    AppUpdateFailed(String),
}

enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

/// A manual Nexus download the app is waiting for in the Downloads folder.
struct Expect {
    dl: u64,
    mod_id: u32,
    uri: String,
    title: String,
    since: std::time::SystemTime,
}

enum DlState {
    /// Waiting for the person's manual download to land in the Downloads folder.
    Waiting,
    Running,
    Done,
    Failed(String),
}

struct Download {
    id: u64,
    name: String,
    done: u64,
    total: u64,
    state: DlState,
    meta: InstalledMod,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Normal,
    Screenshot,
    SelfTest,
}

#[derive(Default)]
struct Hud {
    sidebar: bool,
    topbar: bool,
    statusbar: bool,
    page_header: bool,
}

struct App {
    logo: egui::TextureHandle,
    lib: Library,
    page: Page,
    back_page: Page,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
    store: Option<Vec<NexusMod>>,
    store_err: Option<String>,
    thumbs: HashMap<String, Thumb>,
    thumb_queue: Arc<Mutex<VecDeque<String>>>,
    expect: Arc<Mutex<Vec<Expect>>>,
    details: HashMap<u32, Result<(String, Vec<NexusFile>), String>>,
    user: Option<NexusUser>,
    user_msg: String,
    downloads: Vec<Download>,
    next_dl: u64,
    toasts: Vec<(String, f64, bool)>,
    status: String,
    lib_search: String,
    lib_tab: LibTab,
    lib_sort: LibSort,
    store_search: String,
    store_cat: String,
    store_sort: StoreSort,
    store_shown: usize,
    key_edit: String,
    confirm_delete: Option<String>,
    confirm_remove_all: bool,
    /// Name being typed for a new mod profile (Some while the window is open).
    new_profile: Option<String>,
    export_dialog: bool,
    /// 0 all mods, 1 only enabled, 2+ a profile.
    export_choice: usize,
    /// Pages to go back / forward to (mouse side buttons, Alt+arrows, the arrows in the top bar).
    back_stack: Vec<Page>,
    fwd_stack: Vec<Page>,
    last_page: Page,
    mode: Mode,
    out_file: Option<PathBuf>,
    frame: u64,
    hud: Hud,
    visited: HashSet<Page>,
    test_steps: Vec<serde_json::Value>,
    wiki_query: String,
    /// None: nothing searched; Some(None): searching.
    wiki_results: Option<Option<Result<nexus::WikiIndex, String>>>,
    /// Save editor: what the save holds now (None: not read yet), and the chosen changes.
    save_sum: Option<Result<save::Summary, String>>,
    save_levels: Vec<u32>,
    save_asc: Vec<u32>,
    save_merits: u64,
    save_chips: u64,
    /// Claimed trophies chosen (BiomeIndex, boss ID); None when the save has no trophy wall.
    save_troph: Option<Vec<(i64, String)>>,
    /// Cosmetic node ids chosen per sheet; None when the save has no cosmetics data.
    save_cos: Option<[Vec<i32>; 2]>,
    save_sheet: usize,
    cos_tex: [Option<egui::TextureHandle>; 2],
    /// Enhancement nodes chosen in the tree.
    save_enh_nodes: Vec<i32>,
    runs: Option<Result<Vec<save::Run>, String>>,
    run_open: Option<usize>,
    save_enh: bool,
    shot_after: Option<f64>,
    shot_taken: bool,
    /// The in-app browser for wiki pages (WebView2), its data folder, and where it should sit.
    webview: Option<wry::WebView>,
    web_ctx: Option<wry::WebContext>,
    webview_err: Option<String>,
    webview_rect: Option<egui::Rect>,
    webview_bounds: Option<egui::Rect>,
    wiki_url: String,
    wiki_title: String,
    wiki_articles: HashMap<String, Option<Result<nexus::WikiArticle, String>>>,
    wiki_loaded: String,
    wiki_focus: bool,
    /// Latest public game patch (Steam), once fetched.
    patch: Option<nexus::GamePatch>,
    /// Store filter: 0 all, 1 current, 2 possibly outdated.
    store_fresh: u8,
    /// Nexus files of each installed mod, for spotting updates.
    files: HashMap<u32, Vec<NexusFile>>,
    update_toast_shown: bool,
    /// A newer version of this app on GitHub.
    app_update: Option<velopack::UpdateInfo>,
    app_update_msg: String,
    app_updating: bool,
    shown_page: Page,
    page_since: f64,
    /// Window size/position/maximized: last seen, last saved, and when it last changed.
    win: Option<winstate::WinState>,
    win_saved: Option<winstate::WinState>,
    win_changed_at: f64,
}

/// Every trophy on the wall: each boss in each biome.
fn all_trophies() -> Vec<(i64, String)> {
    (0..save::BIOMES.len() as i64).flat_map(|b| save::BOSSES.iter().map(move |x| (b, x.0.to_string()))).collect()
}

fn main() -> eframe::Result<()> {
    // Velopack's install/update hooks; must run before anything else (it may exit or restart).
    velopack::VelopackApp::build().run();
    let args: Vec<String> = std::env::args().collect();
    let flag = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let (mode, out_file) = match (flag("--screenshot"), flag("--self-test")) {
        (Some(p), _) => (Mode::Screenshot, Some(p)),
        (_, Some(p)) => (Mode::SelfTest, Some(p)),
        _ => (Mode::Normal, None),
    };
    let nxm = args.iter().find(|a| a.starts_with("nxm://")).cloned();
    if mode == Mode::Normal {
        // Another copy is open: hand it the nxm link (or just bring it forward) and quit.
        if let Ok(mut s) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], IPC_PORT).into(), std::time::Duration::from_millis(300)) {
            let _ = std::io::Write::write_all(&mut s, nxm.as_deref().unwrap_or("focus").as_bytes());
            return Ok(());
        }
    }
    let icon = egui::IconData { rgba: icon::icon_rgba(64), width: 64, height: 64 };
    let mut vp = egui::ViewportBuilder::default().with_title(APP_NAME).with_icon(Arc::new(icon)).with_decorations(false).with_inner_size([1280.0, 800.0]).with_min_inner_size([960.0, 620.0]);
    let saved_win = if mode == Mode::Normal { winstate::load(&library::default_data_dir()) } else { None };
    if let Some(s) = saved_win {
        vp = vp.with_inner_size([s.w, s.h]).with_position([s.x, s.y]).with_maximized(s.maximized);
    }
    if mode != Mode::Normal {
        // --tall: a long window, to check pages further down.
        vp = vp.with_active(false).with_inner_size([1280.0, if args.iter().any(|a| a == "--tall") { 1900.0 } else { 800.0 }]);
        #[cfg(windows)]
        {
            vp = vp.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport: vp, ..Default::default() };
    eframe::run_native(APP_NAME, options, Box::new(move |cc| Ok(Box::new(App::new(cc, mode, out_file, nxm, saved_win)))))
}

impl App {
    fn new(cc: &eframe::CreationContext, mode: Mode, out_file: Option<PathBuf>, nxm: Option<String>, saved_win: Option<winstate::WinState>) -> App {
        let (tx, rx) = channel();
        let data_dir = if mode == Mode::SelfTest {
            std::env::temp_dir().join(format!("cmm-selftest-{}", library::now()))
        } else {
            library::default_data_dir()
        };
        let mut lib = Library::load(data_dir);
        if mode == Mode::SelfTest {
            let game = lib.data_dir.join("game");
            let _ = std::fs::create_dir_all(game.join("RogueCore").join("Content").join("Paks"));
            lib.settings.game_dir = game.to_string_lossy().into();
            lib.settings.api_key.clear();
        }
        set_english(lib.settings.lang == "en");
        set_theme(&lib.settings.theme);
        setup_style(&cc.egui_ctx);
        lib.scan();
        if mode == Mode::Normal && lib.settings.reapply_on_start && lib.settings.vanilla_active {
            let _ = lib.apply_all();
        }
        let logo = cc.egui_ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([128, 128], &icon::icon_rgba(128)), egui::TextureOptions::LINEAR);
        let lib_sort = [LibSort::Order, LibSort::Name, LibSort::Recent][(lib.settings.default_sort as usize).min(2)];
        let mut app = App {
            logo,
            key_edit: lib.settings.api_key.clone(),
            lib,
            page: Page::Library,
            back_page: Page::Store,
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            store: None,
            store_err: None,
            thumbs: HashMap::new(),
            thumb_queue: Arc::new(Mutex::new(VecDeque::new())),
            expect: Arc::new(Mutex::new(Vec::new())),
            details: HashMap::new(),
            user: None,
            user_msg: String::new(),
            downloads: Vec::new(),
            next_dl: 1,
            toasts: Vec::new(),
            status: String::new(),
            lib_search: String::new(),
            lib_tab: LibTab::All,
            lib_sort,
            store_search: String::new(),
            store_cat: String::new(),
            store_sort: StoreSort::Endorsements,
            store_shown: 48,
            confirm_delete: None,
            confirm_remove_all: false,
            new_profile: None,
            export_dialog: false,
            export_choice: 0,
            back_stack: Vec::new(),
            fwd_stack: Vec::new(),
            last_page: Page::Library,
            mode,
            out_file,
            frame: 0,
            hud: Hud::default(),
            visited: HashSet::new(),
            test_steps: Vec::new(),
            win: saved_win,
            win_saved: saved_win,
            win_changed_at: 0.0,
            wiki_query: String::new(),
            wiki_results: None,
            save_sum: None,
            save_levels: Vec::new(),
            save_asc: Vec::new(),
            save_merits: 0,
            save_chips: 0,
            save_troph: None,
            save_cos: None,
            save_sheet: 0,
            cos_tex: [None, None],
            save_enh_nodes: Vec::new(),
            runs: None,
            run_open: None,
            save_enh: false,
            shot_after: None,
            shot_taken: false,
            webview: None,
            web_ctx: None,
            webview_err: None,
            webview_rect: None,
            webview_bounds: None,
            wiki_url: nexus::WIKI_MAIN.into(),
            wiki_title: String::new(),
            wiki_articles: HashMap::new(),
            wiki_loaded: String::new(),
            wiki_focus: false,
            patch: None,
            store_fresh: 0,
            files: HashMap::new(),
            update_toast_shown: false,
            app_update: None,
            app_update_msg: String::new(),
            app_updating: false,
            shown_page: Page::Library,
            page_since: 0.0,
        };
        if mode != Mode::SelfTest {
            app.start_thumb_workers();
            app.load_store();
            app.spawn(|| Msg::Patch(nexus::fetch_game_patch()));
            if !app.lib.settings.api_key.is_empty() {
                app.validate_key();
            }
        }
        if mode == Mode::Normal {
            app.start_ipc_listener();
            app.start_download_watcher();
            app.check_app_update();
        }
        if let Some(n) = nxm {
            app.handle_nxm(&n);
        }
        // `--page store|detail:<id>|downloads|add|settings` opens a page first (used to check screens).
        let args: Vec<String> = std::env::args().collect();
        if let Some(l) = args.iter().position(|a| a == "--lang").and_then(|i| args.get(i + 1)) {
            set_english(l == "en"); // this run only; the saved choice is untouched
        }
        if let Some(th) = args.iter().position(|a| a == "--theme").and_then(|i| args.get(i + 1)) {
            set_theme(th); // this run only
            apply_theme(&cc.egui_ctx);
        }
        if let Some(p) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)) {
            match p.as_str() {
                "store" => app.page = Page::Store,
                "downloads" => app.page = Page::Downloads,
                "add" => app.page = Page::AddMods,
                "settings" => app.page = Page::Settings,
                "wiki" => app.page = Page::Wiki,
                "wikiview" => app.open_wiki("Falconer"),
                d if d.starts_with("wiki:") => {
                    app.page = Page::Wiki;
                    app.wiki_query = d[5..].to_string();
                }
                "save" => app.page = Page::SaveEditor,
                "runs" => {
                    app.page = Page::Runs;
                    app.run_open = Some(0);
                }
                d => {
                    if let Some(w) = d.strip_prefix("article:") {
                        app.open_wiki(w);
                    }
                    if let Some(id) = d.strip_prefix("detail:").and_then(|x| x.parse().ok()) {
                        app.open_detail(id);
                    }
                }
            }
        }
        app
    }

    // ---------- background work ----------

    fn spawn(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }

    fn load_store(&mut self) {
        self.store_err = None;
        self.spawn(|| Msg::Store(nexus::fetch_all_mods()));
    }

    fn validate_key(&mut self) {
        let key = self.lib.settings.api_key.clone();
        self.user_msg = t("Wird geprüft…", "Checking…").into();
        self.spawn(move || Msg::User(nexus::validate_key(&key)));
    }

    fn start_ipc_listener(&self) {
        let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", IPC_PORT)) else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let mut t = String::new();
                let _ = std::io::Read::read_to_string(&mut std::io::Read::take(s, 4096), &mut t);
                let _ = tx.send(Msg::Ipc(t));
                ctx.request_repaint();
            }
        });
    }

    fn check_app_update(&mut self) {
        self.app_update_msg = t("Suche nach Updates…", "Checking for updates…").into();
        self.spawn(|| Msg::AppUpdate(updater::check()));
    }

    /// Downloads the new version in the background; Velopack then restarts the app into it.
    fn install_app_update(&mut self) {
        let Some(u) = self.app_update.clone() else { return };
        self.app_updating = true;
        self.spawn(move || Msg::AppUpdateFailed(updater::install(&u).err().unwrap_or_default()));
    }

    /// Watches the Downloads folder for the files the person downloads by hand from Nexus.
    fn start_download_watcher(&self) {
        let (expect, tx, ctx) = (self.expect.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let dir = library::downloads_folder();
            let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                let mut waiting = expect.lock().unwrap();
                if waiting.is_empty() {
                    sizes.clear();
                    continue;
                }
                // Give up after 30 minutes.
                waiting.retain(|e| {
                    let alive = e.since.elapsed().map_or(true, |d| d.as_secs() < 1800);
                    if !alive {
                        let _ = tx.send(Msg::DlDone(e.dl, Err(t("Keine Datei im Downloads-Ordner angekommen (30 Min.)", "No file arrived in the Downloads folder (30 min)").into())));
                    }
                    alive
                });
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                for entry in rd.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    let Ok(meta) = entry.metadata() else { continue };
                    let Ok(modified) = meta.modified() else { continue };
                    // Only finished files (browsers write .crdownload/.part first) whose size stopped changing.
                    let stable = sizes.insert(path.clone(), meta.len()) == Some(meta.len());
                    if !meta.is_file() || !stable || meta.len() == 0 {
                        continue;
                    }
                    if let Some(i) = waiting.iter().position(|e| modified + std::time::Duration::from_secs(5) >= e.since && nexus::is_nexus_download(&name, &e.uri, &e.title, e.mod_id)) {
                        let e = waiting.remove(i);
                        let _ = tx.send(Msg::DlDone(e.dl, Ok(path)));
                        ctx.request_repaint();
                    }
                }
            }
        });
    }

    fn start_thumb_workers(&self) {
        let cache = self.lib.data_dir.join("thumbs");
        let _ = std::fs::create_dir_all(&cache);
        for _ in 0..6 {
            let (q, tx, ctx, cache) = (self.thumb_queue.clone(), self.tx.clone(), self.ctx.clone(), cache.clone());
            std::thread::spawn(move || loop {
                let next = q.lock().unwrap().pop_front();
                let Some(url) = next else {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    continue;
                };
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                url.hash(&mut h);
                let file = cache.join(format!("{:016x}.img", h.finish()));
                let decode = |b: Vec<u8>| image::load_from_memory(&b).ok().map(|i| (b, i));
                // Only real pictures are kept: a busy server can answer with an error page, and a
                // cached error page would hide the picture on that PC for good. A miss is tried again.
                let fetched = std::fs::read(&file).ok().and_then(decode).or_else(|| {
                    [0u64, 1500, 4000].iter().find_map(|wait| {
                        std::thread::sleep(std::time::Duration::from_millis(*wait));
                        nexus::fetch_bytes(&url).and_then(decode)
                    })
                    .inspect(|(b, _)| {
                        let _ = std::fs::write(&file, b);
                    })
                });
                let img = fetched.map(|(_, i)| i).map(|i| {
                    let i = trim_transparent(i.to_rgba8());
                    let i = image::DynamicImage::ImageRgba8(i).thumbnail(640, 640).to_rgba8();
                    egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw())
                });
                let _ = tx.send(Msg::Thumb(url, img));
                ctx.request_repaint();
            });
        }
    }

    fn thumb(&mut self, url: &str) -> Option<egui::TextureHandle> {
        if url.is_empty() {
            return None;
        }
        match self.thumbs.get(url) {
            Some(Thumb::Ready(t)) => Some(t.clone()),
            Some(_) => None,
            None => {
                self.thumbs.insert(url.to_string(), Thumb::Loading);
                self.thumb_queue.lock().unwrap().push_back(url.to_string());
                None
            }
        }
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Store(r) => match r {
                    Ok(v) => {
                        self.store = Some(v);
                        self.link_local_mods();
                        self.check_updates();
                    }
                    Err(e) => self.store_err = Some(e),
                },
                Msg::Thumb(url, img) => {
                    let t = match img {
                        Some(i) => Thumb::Ready(self.ctx.load_texture(&url, i, egui::TextureOptions::LINEAR)),
                        None => Thumb::Failed,
                    };
                    self.thumbs.insert(url, t);
                }
                Msg::Detail(id, r) => {
                    if let Ok((_, files)) = &r {
                        self.files.insert(id, files.clone());
                    }
                    self.details.insert(id, r);
                }
                Msg::User(r) => match r {
                    Ok(u) => {
                        self.user_msg = crate::tf!("Angemeldet als {}{}", "Signed in as {}{}", u.name, if u.is_premium { " (Premium)" } else { "" });
                        self.user = Some(u);
                    }
                    Err(e) => {
                        self.user = None;
                        self.user_msg = e;
                    }
                },
                Msg::DlProgress(id, d, t) => {
                    if let Some(dl) = self.downloads.iter_mut().find(|x| x.id == id) {
                        dl.done = d;
                        dl.total = t;
                    }
                }
                Msg::DlDone(id, r) => self.finish_download(id, r),
                Msg::Wiki(r) => self.wiki_results = Some(Some(r)),
                Msg::WikiArticle(title, r) => {
                    self.wiki_articles.insert(title, Some(r));
                }
                Msg::Nav(true) => self.go_back(),
                Msg::Nav(false) => self.go_forward(),
                Msg::Patch(r) => self.patch = r.ok(),
                Msg::AppUpdate(r) => match r {
                    Ok(Some(u)) => {
                        self.app_update_msg = crate::tf!("Version {} ist verfügbar.", "Version {} is available.", u.TargetFullRelease.Version);
                        self.toast(crate::tf!("App-Update {} verfügbar – unten links installieren", "App update {} available – install it at the bottom left", u.TargetFullRelease.Version), false);
                        self.app_update = Some(u);
                    }
                    Ok(None) => self.app_update_msg = t("Du hast die neueste Version.", "You have the latest version.").into(),
                    Err(e) => self.app_update_msg = e,
                },
                Msg::AppUpdateFailed(e) => {
                    self.app_updating = false;
                    self.toast(crate::tf!("Update fehlgeschlagen: {}", "Update failed: {}", e), true);
                }
                Msg::Files(r) => {
                    if let Ok(map) = r {
                        self.files.extend(map);
                    }
                    let n = self.lib.mods.iter().filter(|m| self.update_available(m)).count();
                    if n > 0 && !self.update_toast_shown {
                        self.update_toast_shown = true;
                        self.toast(crate::tf!("{} Mod-Update(s) verfügbar – siehe Meine Mods → Updates", "{} mod update(s) available – see Mods Library → Updates", n), false);
                    }
                }
                Msg::Ipc(t) => {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    if t.starts_with("nxm://") {
                        self.handle_nxm(&t);
                    }
                }
            }
        }
    }

    fn set_language(&mut self, code: &str) {
        self.lib.settings.lang = code.into();
        set_english(code == "en");
        self.status.clear();
        self.lib.save();
    }

    fn toast(&mut self, text: impl Into<String>, err: bool) {
        let t = text.into();
        self.status = t.clone();
        self.toasts.push((t, self.ctx.input(|i| i.time), err));
    }

    // ---------- mod actions ----------

    fn open_detail(&mut self, id: u32) {
        if !matches!(self.page, Page::Detail(_)) {
            self.back_page = self.page;
        }
        self.page = Page::Detail(id);
        if !matches!(self.details.get(&id), Some(Ok(_))) {
            self.details.remove(&id);
            self.spawn(move || Msg::Detail(id, nexus::fetch_detail(id)));
        }
    }

    fn store_mod(&self, id: u32) -> Option<&NexusMod> {
        self.store.as_ref()?.iter().find(|m| m.id == id)
    }

    fn meta_for(&self, mod_id: u32, file: Option<&NexusFile>, file_id: u32) -> InstalledMod {
        let sm = self.store_mod(mod_id).cloned().unwrap_or_default();
        let file = file.or_else(|| self.files.get(&mod_id).and_then(|v| v.iter().find(|f| f.id == file_id)));
        InstalledMod {
            key: format!("nexus-{mod_id}"),
            name: if sm.name.is_empty() { format!("Mod #{mod_id}") } else { sm.name.clone() },
            author: sm.author.clone(),
            version: file.map(|f| f.version.clone()).filter(|v| !v.is_empty()).unwrap_or(sm.version.clone()),
            nexus_id: Some(mod_id),
            file_id: Some(file_id),
            thumb: sm.thumb.clone(),
            category: sm.category.clone(),
            ..Default::default()
        }
    }

    /// Premium: downloads directly. Everyone else: opens the file on Nexus and waits for it in the
    /// Downloads folder ("Manual download" needs no API key); with a key and the nxm handler,
    /// Nexus's "Mod Manager Download" button works too.
    fn request_download(&mut self, mod_id: u32, file: &NexusFile) {
        let premium = self.user.as_ref().map_or(false, |u| u.is_premium);
        if self.lib.settings.api_key.is_empty() || !premium {
            let id = self.next_dl;
            self.next_dl += 1;
            let meta = self.meta_for(mod_id, Some(file), file.id);
            self.downloads.push(Download { id, name: meta.name.clone(), done: 0, total: 0, state: DlState::Waiting, meta });
            self.expect.lock().unwrap().push(Expect { dl: id, mod_id, uri: file.uri.clone(), title: file.name.clone(), since: std::time::SystemTime::now() });
            library::open_url(&format!("https://www.nexusmods.com/{}/mods/{mod_id}?tab=files&file_id={}", nexus::GAME_DOMAIN, file.id));
            self.toast(
                t(
                    "Nexus geöffnet: klicke dort auf \"Manual download\". Sobald die Datei im Downloads-Ordner ist, installiert die App sie automatisch.",
                    "Nexus opened: click \"Manual download\" there. As soon as the file is in your Downloads folder, the app installs it automatically.",
                ),
                false,
            );
            return;
        }
        let meta = self.meta_for(mod_id, Some(file), file.id);
        self.start_download(meta, file.id, None);
    }

    fn handle_nxm(&mut self, url: &str) {
        let Some(l) = nexus::parse_nxm(url.trim()) else {
            self.toast(t("Dieser Nexus-Link gehört nicht zu Rogue Core.", "This Nexus link isn't for Rogue Core."), true);
            return;
        };
        if self.lib.settings.api_key.is_empty() {
            self.page = Page::Settings;
            self.toast(t("Für Downloads wird dein Nexus API-Schlüssel gebraucht.", "Downloads need your Nexus API key."), true);
            return;
        }
        let meta = self.meta_for(l.mod_id, None, l.file_id);
        self.start_download(meta, l.file_id, Some((l.key, l.expires)));
    }

    fn start_download(&mut self, meta: InstalledMod, file_id: u32, nxm: Option<(String, String)>) {
        let id = self.next_dl;
        self.next_dl += 1;
        let mod_id = meta.nexus_id.unwrap_or(0);
        self.downloads.push(Download { id, name: meta.name.clone(), done: 0, total: 0, state: DlState::Running, meta });
        let key = self.lib.settings.api_key.clone();
        let dir = self.lib.downloads_dir();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = (|| {
                let url = nexus::download_url(&key, mod_id, file_id, nxm.as_ref().map(|(k, e)| (k.as_str(), e.as_str())))?;
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let name = url.split('?').next().and_then(|u| u.rsplit('/').next()).filter(|n| !n.is_empty()).unwrap_or("download.zip");
                let name = name.replace("%20", " ");
                let dest = dir.join(format!("{mod_id}-{file_id}-{name}"));
                let mut last = std::time::Instant::now();
                nexus::download_to(&url, &dest, |d, t| {
                    if last.elapsed().as_millis() > 100 {
                        last = std::time::Instant::now();
                        let _ = tx.send(Msg::DlProgress(id, d, t));
                        ctx.request_repaint();
                    }
                })?;
                Ok(dest)
            })();
            let _ = tx.send(Msg::DlDone(id, r));
            ctx.request_repaint();
        });
        self.toast(t("Download gestartet", "Download started"), false);
    }

    fn finish_download(&mut self, id: u64, r: Result<PathBuf, String>) {
        let Some(i) = self.downloads.iter().position(|d| d.id == id) else { return };
        // An update replaces an installed mod: back the mods up first, as the original does.
        let meta = self.downloads[i].meta.clone();
        let is_update = self.lib.mods.iter().any(|m| m.key == meta.key || (meta.nexus_id.is_some() && m.nexus_id == meta.nexus_id));
        if r.is_ok() && is_update && !self.lib.settings.no_auto_backup {
            if let Err(e) = self.lib.backup("update") {
                self.toast(crate::tf!("Backup vor dem Update fehlgeschlagen: {}", "Backup before the update failed: {}", e), true);
            }
        }
        let res = r.and_then(|p| self.lib.install(&p, meta));
        let name = self.downloads[i].name.clone();
        match res {
            Ok(_) => {
                self.downloads[i].state = DlState::Done;
                self.downloads[i].done = self.downloads[i].total.max(self.downloads[i].done);
                self.toast(crate::tf!("{} installiert", "{} installed", name), false);
                self.check_updates();
            }
            Err(e) => {
                self.downloads[i].state = DlState::Failed(e.clone());
                self.toast(format!("{name}: {e}"), true);
            }
        }
    }

    fn install_local(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            match self.lib.install(&p, InstalledMod { author: "Lokale Datei".into(), category: "Lokal".into(), ..Default::default() }) {
                Ok(_) => self.toast(crate::tf!("{} hinzugefügt", "{} added", p.file_name().unwrap_or_default().to_string_lossy()), false),
                Err(e) => self.toast(e, true),
            }
        }
        self.page = Page::Library;
    }

    /// Reads the Paks folder again and gives what's new its Nexus page and update check
    /// (a game folder picked after the store loaded would otherwise stay all "local").
    fn rescan(&mut self) {
        self.lib.scan();
        self.link_local_mods();
        self.check_updates();
    }

    /// Gives .pak files found in the game folder their Nexus page (picture, author)
    /// when the file name matches a Nexus mod name exactly, ignoring versions and punctuation.
    fn link_local_mods(&mut self) {
        let Some(store) = &self.store else { return };
        let mut changed = false;
        // Undo links a looser name match once made: a local mod keeps its Nexus page only while
        // its own file (or UE4SS folder) name is that page's name.
        for m in self.lib.mods.iter_mut().filter(|m| m.nexus_id.is_some() && (m.key.starts_with("local-") || m.key.starts_with("ue4ss-"))) {
            let pak = m.files.first().and_then(|f| f.rsplit_once('.')).map(|x| library::pretty_name(x.0)).unwrap_or_default();
            let key_stem = library::pretty_name(m.key.split_once('-').map_or("", |x| x.1));
            let own: Vec<String> = [pak, key_stem, library::pretty_name(&m.ue4ss)].into_iter().filter(|n| !n.is_empty()).collect();
            let page = store.iter().find(|s| Some(s.id) == m.nexus_id);
            if !own.is_empty() && page.is_some_and(|s| own.iter().all(|n| name_key(n) != name_key(&s.name))) {
                let ue4ss = !m.ue4ss.is_empty();
                m.nexus_id = None;
                m.name = own[0].clone();
                m.author = "Lokal gefunden".into();
                m.thumb.clear();
                m.category = if ue4ss { "UE4SS" } else { "Lokal" }.into();
                changed = true;
            }
        }
        for m in self.lib.mods.iter_mut().filter(|m| m.nexus_id.is_none() && (m.key.starts_with("local-") || m.key.starts_with("ue4ss-"))) {
            let key = name_key(&m.name);
            if let Some(s) = store.iter().find(|s| !key.is_empty() && name_key(&s.name) == key) {
                m.nexus_id = Some(s.id);
                m.name = s.name.clone();
                m.author = s.author.clone();
                m.thumb = s.thumb.clone();
                m.category = s.category.clone();
                changed = true;
            }
        }
        if changed {
            self.lib.save();
        }
    }

    /// When the game last changed: the public patch date from Steam, else when Steam updated this install.
    fn patch_time(&self) -> Option<u64> {
        let online = self.patch.as_ref().map(|p| p.released).filter(|&t| t > 0);
        online.or_else(|| self.lib.local_build().map(|(_, t)| t).filter(|&t| t > 0))
    }

    /// Some(true): the mod was updated after the last game patch; Some(false): it wasn't.
    /// Nexus says nothing about which game version a mod targets, so its last update date stands in.
    fn fresh(&self, m: &NexusMod) -> Option<bool> {
        let updated = parse_time(&m.updated);
        (updated > 0).then_some(())?;
        Some(updated >= self.patch_time()?)
    }

    fn installed_fresh(&self, m: &InstalledMod) -> Option<bool> {
        self.fresh(self.store_mod(m.nexus_id?)?)
    }

    fn fresh_note(&self, m: &NexusMod) -> Option<String> {
        let patch = self.patch_time()?;
        let name = self.patch.as_ref().map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| t("Spiel-Update", "game update").into());
        Some(crate::tf!(
            "Mod zuletzt aktualisiert am {} · letztes Spiel-Update {} am {}",
            "Mod last updated {} · last game update {} on {}",
            fmt_date(&m.updated),
            name,
            fmt_date(&unix_to_iso(patch))
        ))
    }

    /// "Spiel EA 03.04.00 · Build 26783375" plus a hint when Steam has a newer build.
    fn game_version_text(&self) -> Option<String> {
        let local = self.lib.local_build();
        let patch = self.patch.as_ref();
        let name = patch.map(|p| p.name.clone()).filter(|n| !n.is_empty());
        let mut s = match (&local, &name) {
            (Some((b, _)), Some(n)) if patch.map_or(true, |p| p.buildid.is_empty() || p.buildid == *b) => crate::tf!("Spiel {} · Build {}", "Game {} · build {}", n, b),
            (Some((b, _)), _) => crate::tf!("Spiel-Build {}", "Game build {}", b),
            (None, Some(n)) => crate::tf!("Aktuelle Spielversion {}", "Latest game version {}", n),
            (None, None) => return None,
        };
        if let (Some((b, _)), Some(p)) = (&local, patch) {
            if !p.buildid.is_empty() && p.buildid != *b {
                s.push_str(t(" · Update in Steam verfügbar", " · update available in Steam"));
            }
        }
        Some(s)
    }

    /// Mod profiles: pick one to switch to it, save the mods that are on now as a new profile,
    /// update or delete the chosen one.
    fn profile_bar(&mut self, ui: &mut Ui) {
        let c = pal();
        let active = self.lib.settings.profiles.iter().position(|p| p.name == self.lib.settings.active_profile);
        let now_on = {
            let mut v = self.lib.enabled_keys();
            v.sort();
            v
        };
        let changed = active.is_some_and(|i| {
            let mut v = self.lib.settings.profiles[i].mods.clone();
            v.sort();
            v != now_on
        });
        let mut switch_to = None;
        card(ui, 10, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Profil", "Profile")).family(semibold()).color(c.fg));
                let label = active.map_or(t("Kein Profil", "No profile").to_string(), |i| self.lib.settings.profiles[i].name.clone());
                egui::ComboBox::from_id_salt("profile").selected_text(label).width(220.0).show_ui(ui, |ui| {
                    for (i, p) in self.lib.settings.profiles.iter().enumerate() {
                        if ui.selectable_label(active == Some(i), crate::tf!("{}  ({} Mods)", "{}  ({} mods)", p.name, p.mods.len())).clicked() {
                            switch_to = Some(i);
                        }
                    }
                    if self.lib.settings.profiles.is_empty() {
                        ui.label(RichText::new(t("Noch keine Profile", "No profiles yet")).color(c.muted_fg));
                    }
                });
                if changed {
                    ui.label(RichText::new(t("● geändert", "● changed")).small().color(Color32::from_rgb(240, 190, 70))).on_hover_text(t("Die aktiven Mods weichen vom Profil ab – „Speichern“ übernimmt sie.", "The enabled mods differ from the profile – “Save” takes them over."));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(i) = active {
                        if danger_button(ui, "🗑").on_hover_text(t("Profil löschen (die Mods bleiben)", "Delete profile (the mods stay)")).clicked() {
                            self.lib.settings.profiles.remove(i);
                            self.lib.settings.active_profile.clear();
                            self.lib.save();
                        } else if changed && outline_button(ui, t("💾 Speichern", "💾 Save")).on_hover_text(t("Die jetzt aktiven Mods in dieses Profil übernehmen", "Put the mods that are on now into this profile")).clicked() {
                            self.lib.settings.profiles[i].mods = self.lib.enabled_keys();
                            self.lib.save();
                            self.toast(t("Profil gespeichert", "Profile saved"), false);
                        }
                    }
                    if outline_button(ui, t("➕ Neues Profil", "➕ New profile")).on_hover_text(t("Die jetzt aktiven Mods als Profil speichern", "Save the mods that are on now as a profile")).clicked() {
                        self.new_profile = Some(String::new());
                    }
                });
            });
        });
        ui.add_space(8.0);
        if let Some(i) = switch_to {
            let p = self.lib.settings.profiles[i].clone();
            match self.lib.apply_profile(&p.mods) {
                Ok(()) => {
                    self.lib.settings.active_profile = p.name.clone();
                    self.lib.save();
                    self.toast(crate::tf!("Profil „{}“ aktiv", "Profile “{}” active", p.name), false);
                }
                Err(e) => self.toast(e, true),
            }
        }
    }

    /// The windows for naming a new profile and for choosing what to export.
    fn profile_dialogs(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::new().fill(pal().card).stroke(Stroke::new(1.0f32, pal().border)).corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::same(16));
        if let Some(mut name) = self.new_profile.take() {
            let mut keep = true;
            egui::Window::new(t("Neues Profil", "New profile")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(frame).show(ctx, |ui| {
                ui.label(RichText::new(crate::tf!("Speichert die {} gerade aktiven Mods unter einem Namen.", "Saves the {} mods that are on now under a name.", self.lib.enabled_keys().len())).color(pal().muted_fg));
                ui.add_space(6.0);
                let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text(t("z. B. Multiplayer", "e.g. Multiplayer")).desired_width(280.0));
                r.request_focus();
                let taken = self.lib.settings.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(name.trim()));
                if taken {
                    ui.label(RichText::new(t("Diesen Namen gibt es schon.", "That name is taken.")).small().color(pal().destructive));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = !name.trim().is_empty() && !taken;
                    if ui.add_enabled_ui(ok, |ui| primary_button(ui, t("Speichern", "Save"))).inner.clicked() || (ok && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        self.lib.settings.profiles.push(library::Profile { name: name.trim().to_string(), mods: self.lib.enabled_keys() });
                        self.lib.settings.active_profile = name.trim().to_string();
                        self.lib.save();
                        keep = false;
                    }
                    if outline_button(ui, t("Abbrechen", "Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.new_profile = Some(name);
            }
        }
        if self.export_dialog {
            let mut close = false;
            egui::Window::new(t("Mods exportieren", "Export mods")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(frame).show(ctx, |ui| {
                ui.label(RichText::new(t("Welche Mods sollen in die .zip?", "Which mods go into the .zip?")).color(pal().fg));
                ui.add_space(6.0);
                ui.radio_value(&mut self.export_choice, 0, crate::tf!("Alle Mods ({})", "All mods ({})", self.lib.mods.len()));
                ui.radio_value(&mut self.export_choice, 1, crate::tf!("Nur aktivierte ({})", "Only enabled ({})", self.lib.enabled_keys().len()));
                for (i, p) in self.lib.settings.profiles.iter().enumerate() {
                    ui.radio_value(&mut self.export_choice, i + 2, crate::tf!("Profil „{}“ ({})", "Profile “{}” ({})", p.name, p.mods.len()));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, t("Exportieren…", "Export…")).clicked() {
                        let (only, profile) = match self.export_choice {
                            0 => (None, None),
                            1 => (Some(self.lib.enabled_keys()), None),
                            i => self.lib.settings.profiles.get(i - 2).map_or((None, None), |p| (Some(p.mods.clone()), Some(p.name.clone()))),
                        };
                        close = true;
                        self.export_mods(only, profile);
                    }
                    if outline_button(ui, t("Abbrechen", "Cancel")).clicked() {
                        close = true;
                    }
                });
            });
            if close {
                self.export_dialog = false;
            }
        }
    }

    fn export_mods(&mut self, only: Option<Vec<String>>, profile: Option<String>) {
        let file = profile.as_ref().map_or("rogue-core-mods.zip".to_string(), |p| format!("rogue-core-profil-{}.zip", p.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")));
        let Some(dest) = rfd::FileDialog::new().add_filter("Mod-Paket", &["zip"]).set_file_name(file).save_file() else { return };
        match self.lib.export(&dest, only.as_deref(), profile.as_deref()) {
            Ok(n) => self.toast(crate::tf!("{} Mods exportiert nach {}", "Exported {} mods to {}", n, dest.display()), false),
            Err(e) => self.toast(crate::tf!("Export fehlgeschlagen: {}", "Export failed: {}", e), true),
        }
    }

    fn import_mods(&mut self) {
        let Some(src) = rfd::FileDialog::new().add_filter("Mod-Paket", &["zip"]).pick_file() else { return };
        if !self.lib.settings.no_auto_backup && !self.lib.mods.is_empty() {
            let _ = self.lib.backup("before-import");
        }
        match self.lib.import(&src) {
            Ok(n) => {
                self.link_local_mods();
                self.check_updates();
                self.toast(crate::tf!("{} Mods importiert", "Imported {} mods", n), false);
            }
            Err(e) => self.toast(crate::tf!("Import fehlgeschlagen: {}", "Import failed: {}", e), true),
        }
    }

    /// Asks Nexus for the files of every installed Nexus mod.
    fn check_updates(&mut self) {
        let mut ids: Vec<u32> = self.lib.mods.iter().filter_map(|m| m.nexus_id).collect();
        ids.sort();
        ids.dedup();
        if !ids.is_empty() && self.mode != Mode::SelfTest {
            self.spawn(move || Msg::Files(nexus::fetch_files(&ids)));
        }
    }

    /// The Nexus file that would update this installed mod, if there is one.
    fn pending(&self, m: &InstalledMod) -> Option<&NexusFile> {
        nexus::pending_update(self.files.get(&m.nexus_id?)?, m.file_id, &m.files)
    }

    fn update_available(&self, m: &InstalledMod) -> bool {
        self.pending(m).is_some()
    }

    // ---------- layout ----------

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top").show_separator_line(false)
            .exact_height(44.0)
            .frame(egui::Frame::new().fill(pal().bg).inner_margin(Margin { left: 12, right: 0, top: 0, bottom: 0 }).stroke(Stroke::new(1.0f32, pal().border)))
            .show(ctx, |ui| {
                // The bar is the window's title bar (Windows' own is hidden): drag to move, double-click to maximise.
                let bar = ui.interact(ui.max_rect(), egui::Id::new("titlebar"), Sense::click_and_drag());
                if bar.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if bar.double_clicked() {
                    toggle_maximized(ctx);
                }
                ui.horizontal_centered(|ui| {
                    ui.add_enabled_ui(!self.back_stack.is_empty(), |ui| {
                        if icon_button(ui, "⬅", t("Zurück (Maus-Seitentaste)", "Back (mouse side button)")).clicked() {
                            self.go_back();
                        }
                    });
                    ui.add_enabled_ui(!self.fwd_stack.is_empty(), |ui| {
                        if icon_button(ui, "➡", t("Vor (Maus-Seitentaste)", "Forward (mouse side button)")).clicked() {
                            self.go_forward();
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        window_controls(ui);
                        ui.add_space(10.0);
                        let n = self.lib.active_count();
                        if primary_button(ui, &crate::tf!("▶ Mit Mods starten  ·  {} Mods", "▶ Launch modded  ·  {} mods", n)).clicked() {
                            match self.lib.apply_all() {
                                Ok(()) => {
                                    self.launch();
                                    self.toast(crate::tf!("Spiel startet mit {} Mods", "Starting the game with {} mods", n), false);
                                }
                                Err(e) => self.toast(e, true),
                            }
                        }
                        if outline_button(ui, t("⏵ Ohne Mods starten", "⏵ Launch without mods")).clicked() {
                            match self.lib.suspend_all() {
                                Ok(()) => {
                                    self.launch();
                                    self.toast(t("Spiel startet ohne Mods (auch ohne UE4SS-Mods). \"Mit Mods starten\" schaltet sie wieder ein.", "Starting the game without mods (UE4SS mods too). \"Launch modded\" turns them back on."), false);
                                }
                                Err(e) => self.toast(e, true),
                            }
                        }
                        self.hud.topbar = true;
                    });
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status").show_separator_line(false)
            .exact_height(26.0)
            .frame(egui::Frame::new().fill(pal().bg).inner_margin(Margin::symmetric(12, 4)).stroke(Stroke::new(1.0f32, pal().border)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("Status:").small().color(pal().muted_fg));
                    ui.label(RichText::new(if self.status.is_empty() { t("Bereit", "Ready") } else { self.status.as_str() }).small().color(pal().fg));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("v{VERSION}")).small().color(pal().muted_fg));
                        ui.separator();
                        let (txt, col) = if self.lib.paks_dir().is_some() { (t("• Spiel gefunden", "• Game found"), OK) } else { (t("• Spiel nicht gefunden", "• Game not found"), BAD) };
                        ui.label(RichText::new(txt).small().color(col));
                        if let Some(v) = self.game_version_text() {
                            ui.separator();
                            ui.label(RichText::new(v).small().color(pal().muted_fg));
                        }
                        if let Some(on) = self.lib.ue4ss_state() {
                            ui.separator();
                            let (txt, col) = if on { (t("UE4SS aktiv", "UE4SS on"), pal().muted_fg) } else { (t("UE4SS pausiert", "UE4SS paused"), pal().secondary_fg) };
                            ui.label(RichText::new(txt).small().color(col));
                        }
                        if self.lib.settings.vanilla_active {
                            ui.separator();
                            ui.label(RichText::new(t("Mods pausiert (Vanilla)", "Mods paused (vanilla)")).small().color(pal().secondary_fg));
                        }
                    });
                });
                self.hud.statusbar = true;
            });
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("side").show_separator_line(false)
            .exact_width(214.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(pal().bg).inner_margin(Margin { left: 10, right: 10, top: 4, bottom: 12 }).stroke(Stroke::new(1.0f32, pal().sidebar_border)))
            .show(ctx, |ui| {
                // Logo and name sit in the window's top-left corner, level with the top bar, and drag the window too.
                let (head, drag) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click_and_drag());
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    toggle_maximized(ctx);
                }
                let logo = egui::Rect::from_min_size(egui::pos2(head.left() + 2.0, head.center().y - 16.0), vec2(32.0, 32.0));
                egui::Image::new(egui::load::SizedTexture::new(self.logo.id(), vec2(32.0, 32.0))).paint_at(ui, logo);
                let p = ui.painter();
                p.text(egui::pos2(logo.right() + 10.0, head.center().y - 8.0), egui::Align2::LEFT_CENTER, APP_NAME, egui::FontId::new(14.0, semibold()), pal().fg);
                p.text(egui::pos2(logo.right() + 10.0, head.center().y + 9.0), egui::Align2::LEFT_CENTER, format!("v{VERSION} · Rogue Core"), egui::FontId::proportional(11.5), pal().muted_fg);
                ui.add_space(12.0);
                let running = self.downloads.iter().filter(|d| matches!(d.state, DlState::Running)).count();
                nav_group(ui, t("Allgemein", "General"));
                self.nav_item(ui, "⬇", "Downloads", Page::Downloads, (running > 0).then(|| running.to_string()));
                self.nav_item(ui, "⚙", t("Einstellungen", "Settings"), Page::Settings, None);
                ui.add_space(12.0);
                nav_group(ui, "Mods");
                let n = self.lib.mods.len();
                self.nav_item(ui, "📚", t("Meine Mods", "Mods Library"), Page::Library, Some(n.to_string()));
                self.nav_item(ui, "🔍", t("Mods entdecken", "Mods Store"), Page::Store, None);
                self.nav_item(ui, "➕", t("Mods hinzufügen", "Add Local Mod"), Page::AddMods, None);
                ui.add_space(12.0);
                nav_group(ui, t("Hilfe", "Help"));
                self.nav_item(ui, "📖", "Wiki", Page::Wiki, None);
                ui.add_space(12.0);
                nav_group(ui, t("Spiel", "Game"));
                self.nav_item(ui, "💾", t("Spielstand", "Save file"), Page::SaveEditor, None);
                self.nav_item(ui, "📜", t("Run-Verlauf", "Run history"), Page::Runs, None);
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if let Some(v) = self.app_update.as_ref().map(|u| u.TargetFullRelease.Version.clone()) {
                        let label = if self.app_updating { t("⏳ Update wird installiert…", "⏳ Installing update…").to_string() } else { crate::tf!("⬆ App-Update {}", "⬆ App update {}", v) };
                        if primary_button(ui, &label).clicked() && !self.app_updating {
                            self.install_app_update();
                        }
                        ui.add_space(6.0);
                    }
                    if tab_button(ui, t("🌐  Nexus Mods öffnen", "🌐  Open Nexus Mods"), false).clicked() {
                        library::open_url(&format!("https://www.nexusmods.com/games/{}/mods", nexus::GAME_DOMAIN));
                    }
                    if let Some(p) = self.lib.paks_dir() {
                        if tab_button(ui, t("📁  Paks-Ordner öffnen", "📁  Open Paks folder"), false).clicked() {
                            library::open_folder(&p);
                        }
                    }
                });
                self.hud.sidebar = true;
            });
    }

    fn nav_item(&mut self, ui: &mut Ui, icon: &str, label: &str, page: Page, badge: Option<String>) {
        let active = self.page == page || (page == Page::Store && matches!(self.page, Page::Detail(_))) || (page == Page::Wiki && matches!(self.page, Page::WikiView | Page::WikiArticle));
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        let c = pal();
        let a = ui.ctx().animate_bool_with_time(resp.id.with("a"), active, 0.18);
        let h = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(8), c.muted.gamma_multiply(h * (1.0 - a)));
        p.rect_filled(rect, CornerRadius::same(8), c.primary.gamma_multiply(a));
        let col = lerp_color(lerp_color(c.muted_fg, c.fg, h), c.primary_fg, a);
        let font = egui::FontId::new(14.0, if active { semibold() } else { egui::FontFamily::Proportional });
        p.text(rect.left_center() + vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, icon, egui::FontId::proportional(14.0), col);
        p.text(rect.left_center() + vec2(36.0, 0.0), egui::Align2::LEFT_CENTER, label, font, col);
        if let Some(b) = badge {
            p.text(rect.right_center() - vec2(12.0, 0.0), egui::Align2::RIGHT_CENTER, b, egui::FontId::proportional(12.0), lerp_color(c.muted_fg, c.primary_fg, a));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.page = page;
        }
        ui.add_space(2.0);
    }

    fn page_header(&mut self, ui: &mut Ui, title: &str, badge: Option<String>, subtitle: &str, actions: impl FnOnce(&mut Self, &mut Ui)) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).size(22.0).family(semibold()).color(pal().fg));
                    if let Some(b) = badge {
                        pill(ui, &b, pal().secondary, pal().fg);
                    }
                });
                ui.label(RichText::new(subtitle).color(pal().muted_fg));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| actions(self, ui));
        });
        ui.add_space(12.0);
        self.hud.page_header = true;
    }

    // ---------- pages ----------

    fn page_library(&mut self, ui: &mut Ui) {
        let files: usize = self.lib.mods.iter().map(|m| m.files.len()).sum();
        self.page_header(ui, t("Meine Mods", "Mods Library"), Some(crate::tf!("{} Mod-Dateien", "{} addon files", files)), t("Mods, die du heruntergeladen oder installiert hast", "Mods you have downloaded or installed"), |s, ui| {
            if primary_button(ui, t("➕ Mods hinzufügen", "➕ Add mods")).clicked() {
                s.page = Page::AddMods;
            }
            if outline_button(ui, t("🔄 Neu einlesen", "🔄 Rescan")).clicked() {
                s.rescan();
                s.toast(t("Paks-Ordner neu eingelesen", "Paks folder rescanned"), false);
            }
            if outline_button(ui, t("⬇ Importieren", "⬇ Import")).on_hover_text(t("Mods aus einer exportierten .zip installieren", "Install mods from an exported .zip")).clicked() {
                s.import_mods();
            }
            if outline_button(ui, t("⬆ Exportieren", "⬆ Export")).on_hover_text(t("Mods samt Dateien in eine .zip speichern", "Save mods with their files into a .zip")).clicked() {
                s.export_dialog = true;
            }
        });
        self.profile_bar(ui);
        if self.lib.paks_dir().is_none() {
            notice(ui, t("Der Spielordner von Deep Rock Galactic: Rogue Core wurde nicht gefunden. Lege ihn in den Einstellungen fest.", "The Deep Rock Galactic: Rogue Core game folder was not found. Set it in Settings."), pal().destructive);
            ui.add_space(8.0);
        }
        let updates = self.lib.mods.iter().filter(|m| self.update_available(m)).count();
        if updates > 0 && self.lib_tab != LibTab::Updates {
            let mut show = false;
            card(ui, 12, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::tf!("⬆ {} Mod(s) haben ein Update, das du noch nicht installiert hast.", "⬆ {} mod(s) have an update you haven't installed yet.", updates)).family(semibold()).color(pal().fg));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| show = primary_button(ui, t("Updates anzeigen", "Show updates")).clicked());
                });
            });
            if show {
                self.lib_tab = LibTab::Updates;
            }
            ui.add_space(8.0);
        }
        let counts = [
            self.lib.mods.len(),
            self.lib.mods.iter().filter(|m| m.enabled).count(),
            self.lib.mods.iter().filter(|m| !m.enabled).count(),
            self.lib.mods.iter().filter(|m| self.update_available(m)).count(),
            self.lib.mods.iter().filter(|m| self.installed_fresh(m) == Some(false)).count(),
        ];
        ui.horizontal(|ui| {
            search_box(ui, &mut self.lib_search, t("Mods oder Autoren suchen", "Search mods or authors"), 280.0);
            ui.add_space(8.0);
            for (tab, label, n) in [(LibTab::All, t("Alle", "All"), counts[0]), (LibTab::Active, t("Aktiv", "Enabled"), counts[1]), (LibTab::Inactive, t("Deaktiviert", "Disabled"), counts[2]), (LibTab::Updates, "Updates", counts[3]), (LibTab::Outdated, t("Evtl. veraltet", "Maybe outdated"), counts[4])] {
                if tab_button(ui, &format!("{label}  {n}"), self.lib_tab == tab).clicked() {
                    self.lib_tab = tab;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("libsort")
                    .selected_text(match self.lib_sort { LibSort::Order => t("Installationsreihenfolge", "Install Order"), LibSort::Name => "Name", LibSort::Recent => t("Zuletzt hinzugefügt", "Recently Added") })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.lib_sort, LibSort::Order, t("Installationsreihenfolge", "Install Order"));
                        ui.selectable_value(&mut self.lib_sort, LibSort::Name, "Name");
                        ui.selectable_value(&mut self.lib_sort, LibSort::Recent, t("Zuletzt hinzugefügt", "Recently Added"));
                    });
            });
        });
        ui.add_space(10.0);
        let q = self.lib_search.to_lowercase();
        let mut list: Vec<InstalledMod> = self
            .lib
            .mods
            .iter()
            .filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || m.author.to_lowercase().contains(&q))
            .filter(|m| match self.lib_tab {
                LibTab::All => true,
                LibTab::Active => m.enabled,
                LibTab::Inactive => !m.enabled,
                LibTab::Updates => self.update_available(m),
                LibTab::Outdated => self.installed_fresh(m) == Some(false),
            })
            .cloned()
            .collect();
        match self.lib_sort {
            LibSort::Order => list.sort_by_key(|m| m.order),
            LibSort::Name => list.sort_by_key(|m| m.name.to_lowercase()),
            LibSort::Recent => list.sort_by(|a, b| b.installed_at.cmp(&a.installed_at)),
        }
        if list.is_empty() {
            empty_state(ui, t("Noch keine Mods hier", "No mods here yet"), t("Stöbere unter \"Mods entdecken\" oder füge eine .pak/.zip unter \"Mods hinzufügen\" hinzu.", "Browse the \"Mods Store\" or add a .pak/.zip under \"Add Local Mod\"."));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            grid(ui, list.len(), 196.0, 238.0, |ui, i| self.library_card(ui, &list[i]));
        });
    }

    fn library_card(&mut self, ui: &mut Ui, m: &InstalledMod) {
        let rect = ui.max_rect();
        let resp = ui.interact(rect, ui.id().with(&m.key), Sense::click());
        card_frame(ui, rect, &resp);
        let img = rect.with_max_y(rect.top() + 110.0);
        let tex = if ui.is_rect_visible(rect) { self.thumb(&m.thumb) } else { None };
        draw_cover(ui, img, tex.as_ref(), &m.name);
        if self.update_available(m) {
            overlay_badge(ui, img, t("⬆ Update verfügbar", "⬆ Update available"), Color32::from_rgb(30, 60, 110));
        } else if m.nexus_id.is_none() {
            overlay_badge(ui, img, if m.ue4ss.is_empty() { t("Lokal", "Local") } else { "UE4SS" }, pal().secondary);
        }
        if self.installed_fresh(m) == Some(false) {
            overlay_badge_at(ui, img, t("⚠ Evtl. veraltet", "⚠ Maybe outdated"), WARN, true);
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 0.0)).with_min_y(img.bottom() + 8.0)));
        inner.add(egui::Label::new(RichText::new(&m.name).family(semibold()).color(pal().fg)).truncate());
        let by = if m.author.is_empty() { t("Unbekannt", "Unknown").to_string() } else { if matches!(m.author.as_str(), "Lokal gefunden" | "Lokale Datei") { stored_label(&m.author) } else { crate::tf!("Von {}", "By {}", m.author) } };
        inner.add(egui::Label::new(RichText::new(by).small().color(pal().muted_fg)).truncate());
        if !m.version.is_empty() {
            inner.label(RichText::new(format!("Version {}", m.version)).small().color(pal().muted_fg));
        }
        if let Some(u) = self.pending(m) {
            let v = if u.version.is_empty() { u.name.clone() } else { format!("{} {}", u.name, u.version) };
            inner.add(egui::Label::new(RichText::new(crate::tf!("⬆ Neu: {}", "⬆ New: {}", v)).small().color(pal().primary)).truncate());
        }
        let bottom = egui::Rect::from_min_max(egui::pos2(rect.left() + 10.0, rect.bottom() - 34.0), egui::pos2(rect.right() - 10.0, rect.bottom() - 6.0));
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(bottom).layout(Layout::left_to_right(Align::Center)));
        if icon_button(&mut row, "🗑", t("Entfernen", "Remove")).clicked() {
            self.confirm_delete = Some(m.key.clone());
        }
        if let Some(id) = m.nexus_id {
            if icon_button(&mut row, "🌐", t("Auf Nexus ansehen", "View on Nexus")).clicked() {
                library::open_url(&format!("https://www.nexusmods.com/{}/mods/{id}", nexus::GAME_DOMAIN));
            }
        }
        row.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut on = m.enabled;
            if toggle(ui, &mut on).on_hover_text(if m.enabled { "Aktiv – klicken zum Ausschalten" } else { "Aus – klicken zum Einschalten" }).changed() {
                match self.lib.set_enabled(&m.key, on) {
                    Ok(()) => self.status = format!("{} {}", m.name, if on { t("eingeschaltet", "enabled") } else { t("ausgeschaltet", "disabled") }),
                    Err(e) => self.toast(e, true),
                }
            }
        });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            if let Some(id) = m.nexus_id {
                self.open_detail(id);
            }
        }
    }

    fn page_store(&mut self, ui: &mut Ui) {
        let total = self.store.as_ref().map(|s| s.len());
        self.page_header(ui, t("Mods entdecken", "Mods Store"), total.map(|n| crate::tf!("{} Mods", "{} mods", n)), t("Alle Mods für Deep Rock Galactic: Rogue Core von Nexus Mods", "All Deep Rock Galactic: Rogue Core mods from Nexus Mods"), |s, ui| {
            if outline_button(ui, t("🌐 Auf Nexus öffnen", "🌐 Open on Nexus")).clicked() {
                library::open_url(&format!("https://www.nexusmods.com/games/{}/mods", nexus::GAME_DOMAIN));
            }
            if outline_button(ui, t("🔄 Aktualisieren", "🔄 Refresh")).clicked() {
                s.store = None;
                s.load_store();
            }
        });
        let Some(all) = self.store.clone() else {
            match self.store_err.clone() {
                Some(e) => {
                    notice(ui, &crate::tf!("Nexus Mods konnte nicht geladen werden: {}", "Couldn't load Nexus Mods: {}", e), pal().destructive);
                    if outline_button(ui, t("Erneut versuchen", "Try again")).clicked() {
                        self.load_store();
                    }
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(t("Mods werden von Nexus geladen…", "Loading mods from Nexus…")).color(pal().muted_fg));
                    });
                }
            }
            return;
        };
        let mut cats: Vec<String> = all.iter().map(|m| m.category.clone()).filter(|c| !c.is_empty()).collect();
        cats.sort();
        cats.dedup();
        let before = (self.store_search.clone(), self.store_cat.clone(), self.store_sort as u8);
        ui.horizontal(|ui| {
            search_box(ui, &mut self.store_search, t("Mods oder Autoren suchen", "Search mods or authors"), 300.0);
            egui::ComboBox::from_id_salt("cat")
                .selected_text(if self.store_cat.is_empty() { t("Alle Kategorien", "All Categories").to_string() } else { self.store_cat.clone() })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.store_cat, String::new(), t("Alle Kategorien", "All Categories"));
                    for c in &cats {
                        ui.selectable_value(&mut self.store_cat, c.clone(), c);
                    }
                });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("storesort").selected_text(store_sort_label(self.store_sort)).show_ui(ui, |ui| {
                    for s in [StoreSort::Endorsements, StoreSort::Downloads, StoreSort::Updated, StoreSort::Newest, StoreSort::Name] {
                        ui.selectable_value(&mut self.store_sort, s, store_sort_label(s));
                    }
                });
                ui.label(RichText::new(t("Sortieren nach", "Sort by")).color(pal().muted_fg));
                let fresh_labels = [t("Alle Stände", "Any status"), t("✔ Fürs aktuelle Spiel", "✔ For the current game"), t("⚠ Evtl. veraltet", "⚠ Maybe outdated")];
                egui::ComboBox::from_id_salt("fresh").selected_text(fresh_labels[self.store_fresh as usize]).show_ui(ui, |ui| {
                    for (i, l) in fresh_labels.iter().enumerate() {
                        ui.selectable_value(&mut self.store_fresh, i as u8, *l);
                    }
                });
            });
        });
        if before != (self.store_search.clone(), self.store_cat.clone(), self.store_sort as u8) {
            self.store_shown = 48;
        }
        ui.add_space(10.0);
        let q = self.store_search.to_lowercase();
        let mut list: Vec<NexusMod> = all
            .into_iter()
            .filter(|m| self.lib.settings.show_adult || !m.adult)
            .filter(|m| self.store_cat.is_empty() || m.category == self.store_cat)
            .filter(|m| match self.store_fresh { 1 => self.fresh(m) == Some(true), 2 => self.fresh(m) == Some(false), _ => true })
            .filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || m.author.to_lowercase().contains(&q) || m.summary.to_lowercase().contains(&q))
            .collect();
        match self.store_sort {
            StoreSort::Endorsements => list.sort_by(|a, b| b.endorsements.cmp(&a.endorsements)),
            StoreSort::Downloads => list.sort_by(|a, b| b.downloads.cmp(&a.downloads)),
            StoreSort::Updated => list.sort_by(|a, b| b.updated.cmp(&a.updated)),
            StoreSort::Newest => list.sort_by(|a, b| b.created.cmp(&a.created)),
            StoreSort::Name => list.sort_by_key(|m| m.name.to_lowercase()),
        }
        if list.is_empty() {
            empty_state(ui, t("Keine Mods gefunden", "No mods found"), t("Versuche einen anderen Suchbegriff oder eine andere Kategorie.", "Try another search or category."));
            return;
        }
        let shown = list.len().min(self.store_shown);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            grid(ui, shown, 230.0, 272.0, |ui, i| self.store_card(ui, &list[i]));
            if shown < list.len() {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    if outline_button(ui, &crate::tf!("Mehr laden ({} weitere)", "Load more ({} more)", list.len() - shown)).clicked() {
                        self.store_shown += 48;
                    }
                });
            }
        });
    }

    fn store_card(&mut self, ui: &mut Ui, m: &NexusMod) {
        let rect = ui.max_rect();
        let resp = ui.interact(rect, ui.id().with(("store", m.id)), Sense::click());
        card_frame(ui, rect, &resp);
        let img = rect.with_max_y(rect.top() + 128.0);
        let tex = if ui.is_rect_visible(rect) { self.thumb(&m.thumb) } else { None };
        draw_cover(ui, img, tex.as_ref(), &m.name);
        if let Some(x) = self.lib.mods.iter().find(|x| x.nexus_id == Some(m.id)) {
            if self.update_available(x) {
                overlay_badge(ui, img, t("⬆ Update", "⬆ Update"), pal().primary);
            } else {
                overlay_badge(ui, img, t("✔ Installiert", "✔ Installed"), pal().secondary);
            }
        } else if is_new(&m.created) {
            overlay_badge(ui, img, t("Neu", "New"), NEW);
        }
        match self.fresh(m) {
            // About the game's last patch, not about the version you have installed.
            Some(true) => overlay_badge_at(ui, img, t("✔ Fürs aktuelle Spiel", "✔ For the current game"), FRESH, true),
            Some(false) => overlay_badge_at(ui, img, t("⚠ Evtl. veraltet", "⚠ Maybe outdated"), WARN, true),
            None => {}
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 0.0)).with_min_y(img.bottom() + 8.0).with_max_y(rect.bottom() - 30.0)));
        inner.add(egui::Label::new(RichText::new(&m.name).family(semibold()).color(pal().fg)).truncate());
        inner.add(egui::Label::new(RichText::new(crate::tf!("Von {}", "By {}", m.author)).small().color(pal().muted_fg)).truncate());
        inner.add_space(2.0);
        inner.add(egui::Label::new(RichText::new(shorten(&m.summary, 95)).small().color(pal().muted_fg)).wrap());
        let p = ui.painter();
        let y = rect.bottom() - 16.0;
        p.text(egui::pos2(rect.left() + 10.0, y), egui::Align2::LEFT_CENTER, format!("⬇ {}   👍 {}", short_num(m.downloads), short_num(m.endorsements)), egui::FontId::proportional(12.0), pal().muted_fg);
        p.text(egui::pos2(rect.right() - 10.0, y), egui::Align2::RIGHT_CENTER, &m.category, egui::FontId::proportional(11.0), pal().secondary_fg);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_detail(m.id);
        }
    }

    fn page_detail(&mut self, ui: &mut Ui, id: u32) {
        if ui.add(egui::Button::new(RichText::new(t("⬅ Zurück", "⬅ Back")).color(pal().muted_fg)).frame(false)).clicked() {
            self.page = self.back_page;
        }
        ui.add_space(6.0);
        let m = self.store_mod(id).cloned();
        let installed = self.lib.mods.iter().find(|x| x.nexus_id == Some(id)).cloned();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let w = (ui.available_width() * 0.42).min(520.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0), Sense::hover());
                let tex = m.as_ref().and_then(|m| self.thumb(&m.picture));
                draw_cover_rounded(ui, r, tex.as_ref(), m.as_ref().map_or("", |m| m.name.as_str()), CornerRadius::same(RADIUS));
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    let name = m.as_ref().map(|m| m.name.clone()).or(installed.as_ref().map(|i| i.name.clone())).unwrap_or(format!("Mod #{id}"));
                    ui.label(RichText::new(name).size(24.0).family(semibold()).color(pal().fg));
                    if let Some(m) = &m {
                        ui.label(RichText::new(crate::tf!("Von {}", "By {}", m.author)).color(pal().muted_fg));
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            pill(ui, &m.category, pal().secondary, pal().secondary_fg);
                            if !m.version.is_empty() {
                                pill(ui, &format!("Version {}", m.version), pal().muted, pal().fg);
                            }
                            pill(ui, &crate::tf!("Aktualisiert {}", "Updated {}", fmt_date(&m.updated)), pal().muted, pal().fg);
                            match self.fresh(m) {
                                Some(true) => pill(ui, t("✔ Fürs aktuelle Spiel", "✔ For the current game"), FRESH, on(FRESH)),
                                Some(false) => pill(ui, t("⚠ Evtl. veraltet", "⚠ Maybe outdated"), WARN, on(WARN)),
                                None => {}
                            }
                        });
                        if let Some(line) = self.fresh_note(m) {
                            ui.label(RichText::new(line).small().color(pal().muted_fg));
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new(crate::tf!("⬇ {} Downloads    👍 {} Empfehlungen", "⬇ {} downloads    👍 {} endorsements", short_num(m.downloads), short_num(m.endorsements))).color(pal().muted_fg));
                        ui.add_space(6.0);
                        ui.label(RichText::new(&m.summary).color(pal().fg));
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if outline_button(ui, t("🌐 Auf Nexus ansehen", "🌐 View on Nexus")).clicked() {
                            library::open_url(&format!("https://www.nexusmods.com/{}/mods/{id}", nexus::GAME_DOMAIN));
                        }
                        if let Some(i) = &installed {
                            ui.add_space(8.0);
                            let mut on = i.enabled;
                            if toggle(ui, &mut on).changed() {
                                if let Err(e) = self.lib.set_enabled(&i.key, on) {
                                    self.toast(e, true);
                                }
                            }
                            ui.label(RichText::new(crate::tf!("Installiert{}", "Installed{}", if i.version.is_empty() { String::new() } else { format!(" (Version {})", i.version) })).color(pal().secondary_fg));
                            if let Some(u) = self.pending(i) {
                                pill(ui, &crate::tf!("⬆ Update: {} {}", "⬆ Update: {} {}", u.name, u.version), pal().primary, pal().primary_fg);
                            }
                        }
                    });
                });
            });
            ui.add_space(18.0);
            match self.details.get(&id).cloned() {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(t("Dateien werden geladen…", "Loading files…")).color(pal().muted_fg));
                    });
                }
                Some(Err(e)) => {
                    notice(ui, &format!("Details konnten nicht geladen werden: {e}"), pal().destructive);
                    if outline_button(ui, t("Erneut versuchen", "Try again")).clicked() {
                        self.details.remove(&id);
                        self.open_detail(id);
                    }
                }
                Some(Ok((desc, files))) => {
                    section_title(ui, t("Dateien", "Files"));
                    let premium = self.user.as_ref().map_or(false, |u| u.is_premium);
                    // The installed file: by its id; for mods added by hand by the version in its
                    // record or pak name; else by when its pak was built: a file goes up on Nexus
                    // after its pak is made, so it's the first upload from then on.
                    let installed_id = installed.as_ref().and_then(|i| {
                        let shown = |f: &&NexusFile| f.category != "ARCHIVED";
                        i.file_id
                            .or_else(|| {
                                let v = Some(i.version.clone()).filter(|v| !v.is_empty()).or_else(|| i.files.iter().find_map(|n| nexus::version_in_name(n)))?;
                                files.iter().filter(shown).filter(|f| !f.version.is_empty() && nexus::same_version(&f.version, &v)).max_by_key(|f| f.date).map(|f| f.id)
                            })
                            .or_else(|| {
                                let built = self.lib.file_time(i)?;
                                files.iter().filter(shown).filter(|f| f.date + 3600 >= built).min_by_key(|f| f.date).map(|f| f.id)
                            })
                    });
                    let installed_date = installed_id.and_then(|id| files.iter().find(|f| f.id == id)).map(|f| f.date);
                    let newest_date = files.iter().filter(|f| f.category != "ARCHIVED").map(|f| f.date).max().unwrap_or(0);
                    for f in files.iter().filter(|f| f.category != "ARCHIVED") {
                        card(ui, 12, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&f.name).family(semibold()).color(pal().fg));
                                        pill(ui, &file_cat(&f.category), pal().secondary, pal().secondary_fg);
                                        let is_update = installed.as_ref().and_then(|i| self.pending(i)).map_or(false, |u| u.id == f.id);
                                        if is_update {
                                            pill(ui, t("⬆ Update für dich", "⬆ Update for you"), pal().primary, pal().primary_fg);
                                        }
                                    });
                                    ui.label(RichText::new(format!("Version {} · {}", if f.version.is_empty() { "–" } else { &f.version }, fmt_size(f.size))).small().color(pal().muted_fg));
                                    if !f.description.is_empty() {
                                        ui.label(RichText::new(&f.description).small().color(pal().muted_fg));
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if installed_id == Some(f.id) {
                                        // The installed version: a badge instead of a download button.
                                        if outline_button(ui, t("Neu installieren", "Reinstall")).clicked() {
                                            self.request_download(id, f);
                                        }
                                        pill(ui, t("✔ Installiert", "✔ Installed"), FRESH, on(FRESH));
                                    } else {
                                        // Only the newest file is offered as the update.
                                        let newer = installed_date.is_some_and(|d| f.date > d && f.date == newest_date);
                                        let label = if newer {
                                            t("⬆ Auf diese Version updaten", "⬆ Update to this version")
                                        } else if installed.is_some() {
                                            t("⬇ Diese Version installieren", "⬇ Install this version")
                                        } else if premium {
                                            t("⬇ Herunterladen & installieren", "⬇ Download & install")
                                        } else {
                                            t("⬇ Herunterladen", "⬇ Download")
                                        };
                                        let is_newest = newer || installed.as_ref().and_then(|i| self.pending(i)).map_or(false, |u| u.id == f.id);
                                        let clicked = if is_newest || installed.is_none() { primary_button(ui, label).clicked() } else { outline_button(ui, label).clicked() };
                                        if clicked {
                                            self.request_download(id, f);
                                        }
                                    }
                                });
                            });
                        });
                        ui.add_space(6.0);
                    }
                    let archived = files.iter().filter(|f| f.category == "ARCHIVED").count();
                    if archived > 0 {
                        ui.label(RichText::new(crate::tf!("{} archivierte Datei(en) ausgeblendet", "{} archived file(s) hidden", archived)).small().color(pal().muted_fg));
                    }
                    if !premium {
                        ui.add_space(4.0);
                        ui.label(RichText::new(t("Ohne Nexus Premium öffnet \"Herunterladen\" die Datei auf Nexus (dort mit deinem kostenlosen Nexus-Konto angemeldet sein). Klicke \"Manual download\" – sobald die Datei in deinem Downloads-Ordner ist, installiert die App sie von selbst. Ein API-Schlüssel ist dafür nicht nötig.", "Without Nexus Premium, \"Download\" opens the file on Nexus (be signed in with your free Nexus account). Click \"Manual download\" – as soon as the file is in your Downloads folder, the app installs it by itself. No API key needed.")).small().color(pal().muted_fg));
                    }
                    ui.add_space(14.0);
                    section_title(ui, t("Beschreibung", "Description"));
                    card(ui, 14, |ui| {
                        ui.label(RichText::new(if desc.is_empty() { t("Keine Beschreibung.", "No description.") } else { desc.as_str() }).color(pal().fg));
                    });
                }
            }
        });
    }

    fn page_downloads(&mut self, ui: &mut Ui) {
        let dir = self.lib.downloads_dir();
        self.page_header(ui, "Downloads", None, t("Laufende und fertige Downloads von Nexus Mods", "Running and finished downloads from Nexus Mods"), |s, ui| {
            if outline_button(ui, t("📁 Download-Ordner", "📁 Download folder")).clicked() {
                let _ = std::fs::create_dir_all(&dir);
                library::open_folder(&dir);
            }
            if outline_button(ui, t("🗑 Alle löschen", "🗑 Clear all")).on_hover_text(t("Leert die Liste; Warten auf Downloads wird abgebrochen.", "Empties the list; waiting for downloads stops.")).clicked() {
                s.downloads.clear();
                s.expect.lock().unwrap().clear();
            }
            if outline_button(ui, t("Fertige entfernen", "Clear finished")).clicked() {
                s.downloads.retain(|d| matches!(d.state, DlState::Running | DlState::Waiting));
            }
        });
        if self.downloads.is_empty() {
            empty_state(ui, t("Noch keine Downloads", "No downloads yet"), t("Wähle unter \"Mods entdecken\" einen Mod und lade eine Datei herunter.", "Pick a mod in the \"Mods Store\" and download a file."));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for d in self.downloads.iter().rev() {
                card(ui, 12, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&d.name).family(semibold()).color(pal().fg));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (t, c) = match &d.state {
                                DlState::Waiting => (t("Warte auf deinen Download von Nexus…", "Waiting for your download from Nexus…").to_string(), pal().secondary_fg),
                                DlState::Running => (t("Lädt…", "Downloading…").to_string(), pal().primary),
                                DlState::Done => (t("✔ Installiert", "✔ Installed").to_string(), OK),
                                DlState::Failed(e) => (format!("✖ {e}"), BAD),
                            };
                            ui.label(RichText::new(t).color(c));
                        });
                    });
                    let frac = if d.total > 0 { d.done as f32 / d.total as f32 } else if matches!(d.state, DlState::Done) { 1.0 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(frac).desired_height(6.0).fill(pal().primary));
                    ui.label(RichText::new(format!("{} / {}", fmt_size(d.done), if d.total > 0 { fmt_size(d.total) } else { "?".into() })).small().color(pal().muted_fg));
                });
                ui.add_space(6.0);
            }
        });
    }

    fn page_add(&mut self, ui: &mut Ui) {
        self.page_header(ui, t("Mods hinzufügen", "Add Mods"), None, t("Lade Mod-Dateien hoch. Ziehen & Ablegen wird unterstützt.", "Upload mod files. Drag & drop is supported."), |_, _| {});
        let mut picked = None;
        card(ui, 16, |ui| {
            ui.label(RichText::new(t("Dateien hochladen", "Upload Files")).size(16.0).family(semibold()).color(pal().fg));
            ui.label(RichText::new(t("Lege eine .pak-Datei oder ein .zip-Archiv ab. Die .pak (mit .utoc/.ucas) landet im Paks-Ordner des Spiels.", "Drop a .pak or a .zip archive. The .pak (with .utoc/.ucas) goes into the game's Paks folder.")).color(pal().muted_fg));
            ui.add_space(12.0);
            let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, CornerRadius::same(RADIUS), if hovering || resp.hovered() { pal().secondary } else { pal().bg });
            dashed_rect(p, r.shrink(1.0), if hovering { pal().primary } else { pal().muted_fg });
            p.text(r.center() - vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, "⬆", egui::FontId::proportional(30.0), pal().primary);
            p.text(r.center() + vec2(0.0, 20.0), egui::Align2::CENTER_CENTER, t("Dateien hier ablegen oder klicken zum Auswählen", "Drop files here, or click to select"), egui::FontId::proportional(15.0), pal().fg);
            p.text(r.center() + vec2(0.0, 42.0), egui::Align2::CENTER_CENTER, ".pak · .zip", egui::FontId::proportional(12.0), pal().muted_fg);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                picked = rfd::FileDialog::new().add_filter("Mods", &["zip", "7z", "rar", "pak"]).pick_files();
            }
            ui.add_space(8.0);
            ui.label(RichText::new(t(".zip, .7z, .rar und lose .pak-Dateien. .7z/.rar entpackt Windows selbst – klappt das nicht, bitte vorher entpacken.", ".zip, .7z, .rar and loose .pak files. Windows unpacks .7z/.rar itself – if that fails, please unpack them first.")).small().color(pal().muted_fg));
        });
        if let Some(files) = picked {
            self.install_local(files);
        }
    }

    fn go_back(&mut self) {
        if let Some(p) = self.back_stack.pop() {
            self.fwd_stack.push(self.page);
            self.show_page(p);
        }
    }

    fn go_forward(&mut self) {
        if let Some(p) = self.fwd_stack.pop() {
            self.back_stack.push(self.page);
            self.show_page(p);
        }
    }

    /// Opens a page from the history without recording it again.
    fn show_page(&mut self, p: Page) {
        self.page = p;
        self.last_page = p;
        if let Page::Detail(id) = p {
            if !matches!(self.details.get(&id), Some(Ok(_))) {
                self.details.remove(&id);
                self.spawn(move || Msg::Detail(id, nexus::fetch_detail(id)));
            }
        }
    }

    fn launch(&mut self) {
        library::launch_game();
        if self.lib.settings.minimize_on_launch {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    fn remove_all_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_remove_all {
            return;
        }
        let n = self.lib.mods.len();
        egui::Window::new(t("Alle Mods entfernen?", "Remove all mods?"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(egui::Frame::new().fill(pal().card).stroke(Stroke::new(1.0f32, pal().border)).corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                ui.label(RichText::new(crate::tf!("Alle {} Mods werden aus dem Spielordner gelöscht.", "All {} mods will be deleted from the game folder.", n)).color(pal().fg));
                if !self.lib.settings.no_auto_backup {
                    ui.label(RichText::new(t("Vorher wird automatisch ein Backup erstellt.", "A backup is made first.")).small().color(pal().muted_fg));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if danger_button(ui, t("Alle entfernen", "Remove all")).clicked() {
                        let backed_up = self.lib.settings.no_auto_backup || self.lib.backup("before-remove-all").is_ok();
                        if !backed_up {
                            self.toast(t("Backup fehlgeschlagen – nichts wurde gelöscht.", "Backup failed – nothing was deleted."), true);
                        } else {
                            match self.lib.remove_all() {
                                Ok(n) => self.toast(crate::tf!("{} Mods entfernt", "{} mods removed", n), false),
                                Err(e) => self.toast(e, true),
                            }
                        }
                        self.confirm_remove_all = false;
                    }
                    if outline_button(ui, t("Abbrechen", "Cancel")).clicked() {
                        self.confirm_remove_all = false;
                    }
                });
            });
    }

    fn page_settings(&mut self, ui: &mut Ui) {
        self.page_header(ui, t("Einstellungen", "Settings"), None, t("Anwendung, Darstellung, Spiel, Nexus, Backups und Daten", "Application, appearance, game, Nexus, backups and data"), |_, _| {});
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut save = false;
            settings_card(ui, t("Anwendung", "Application"), |ui| {
                setting_row(ui, t("Sprache", "Language"), t("Sprache der ganzen App.", "Language of the whole app."), |ui| {
                    for (code, label) in [("en", "English"), ("de", "Deutsch")] {
                        let on = (code == "en") == is_english();
                        if tab_button(ui, label, on).clicked() && !on {
                            self.set_language(code);
                        }
                    }
                });
                let s = &mut self.lib.settings;
                let mut auto_update = !s.no_auto_update;
                setting_row(ui, t("Automatische Updates", "Automatic updates"), t("Beim Start nach neuen App-Versionen suchen.", "Check for new app versions at start."), |ui| {
                    if toggle(ui, &mut auto_update).changed() {
                        save = true;
                    }
                });
                s.no_auto_update = !auto_update;
                setting_row(ui, t("Mods beim Start wieder anwenden", "Reapply mods at start"), t("Wurde zuletzt ohne Mods gestartet, schaltet die App sie beim Öffnen wieder ein.", "If the last launch was without mods, the app switches them back on when it opens."), |ui| {
                    save |= toggle(ui, &mut s.reapply_on_start).changed();
                });
                setting_row(ui, t("Nach Spielstart minimieren", "Minimise after launching"), t("Die App verschwindet in die Taskleiste, sobald das Spiel startet.", "The app goes to the taskbar once the game starts."), |ui| {
                    save |= toggle(ui, &mut s.minimize_on_launch).changed();
                });
                let sorts = [t("Installationsreihenfolge", "Install Order"), "Name", t("Zuletzt hinzugefügt", "Recently Added")];
                let mut sort = (s.default_sort as usize).min(2);
                setting_row(ui, t("Standard-Sortierung", "Default sort"), t("Sortierung von \"Meine Mods\" beim Start.", "Sort of the Mods Library at start."), |ui| {
                    egui::ComboBox::from_id_salt("defsort").selected_text(sorts[sort]).show_ui(ui, |ui| {
                        for (i, l) in sorts.iter().enumerate() {
                            ui.selectable_value(&mut sort, i, *l);
                        }
                    });
                });
                if sort as u8 != s.default_sort {
                    s.default_sort = sort as u8;
                    self.lib_sort = [LibSort::Order, LibSort::Name, LibSort::Recent][sort];
                    save = true;
                }
            });
            settings_card(ui, t("Darstellung", "Appearance"), |ui| {
                ui.label(RichText::new(t("Design", "Theme")).color(pal().fg));
                ui.label(RichText::new(t("Farben der ganzen App.", "Colours of the whole app.")).small().color(pal().muted_fg));
                ui.add_space(6.0);
                let current = pal().id;
                ui.horizontal_wrapped(|ui| {
                    for th in THEMES {
                        if theme_tile(ui, &th, th.id == current).clicked() {
                            self.lib.settings.theme = th.id.into();
                            set_theme(th.id);
                            apply_theme(ui.ctx());
                            save = true;
                        }
                    }
                });
                ui.add_space(8.0);
                setting_row(ui, t("Mods für Erwachsene anzeigen", "Show adult mods"), t("Im Mod-Store von Nexus.", "In the Nexus mods store."), |ui| {
                    save |= toggle(ui, &mut self.lib.settings.show_adult).changed();
                });
            });
            settings_card(ui, t("Spiel", "Game"), |ui| {
                ui.label(RichText::new(t("Ordner von Deep Rock Galactic: Rogue Core", "Deep Rock Galactic: Rogue Core folder")).color(pal().muted_fg));
                ui.horizontal(|ui| {
                    let mut dir = self.lib.settings.game_dir.clone();
                    ui.add(egui::TextEdit::singleline(&mut dir).desired_width(460.0).interactive(false));
                    if outline_button(ui, t("Ändern…", "Change…")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.lib.settings.game_dir = d.to_string_lossy().into();
                            self.rescan();
                        }
                    }
                    if outline_button(ui, t("Automatisch suchen", "Find automatically")).clicked() {
                        match library::detect_game_dir() {
                            Some(g) => {
                                self.lib.settings.game_dir = g.to_string_lossy().into();
                                self.rescan();
                                self.toast(t("Spiel gefunden", "Game found"), false);
                            }
                            None => self.toast(t("Spiel in den Steam-Bibliotheken nicht gefunden", "Game not found in the Steam libraries"), true),
                        }
                    }
                });
                match self.lib.paks_dir() {
                    Some(p) => {
                        if let Some(v) = self.game_version_text() {
                            ui.label(RichText::new(v).color(pal().fg));
                        }
                        ui.label(RichText::new(crate::tf!("✔ Paks-Ordner: {}", "✔ Paks folder: {}", p.display())).small().color(OK));
                        if let Some(u) = self.lib.ue4ss_mods_dir() {
                            ui.label(RichText::new(crate::tf!("✔ UE4SS-Mods: {}", "✔ UE4SS mods: {}", u.display())).small().color(OK));
                        }
                    }
                    None => {
                        ui.label(RichText::new(t("✖ Kein Paks-Ordner (RogueCore\\Content\\Paks) gefunden", "✖ No Paks folder (RogueCore\\Content\\Paks) found")).small().color(BAD));
                    }
                }
            });
            settings_card(ui, "Nexus Mods", |ui| {
                ui.label(RichText::new(t("Persönlicher API-Schlüssel – nötig zum Herunterladen. Mods ansehen geht auch ohne.", "Personal API key – needed for downloads. Browsing works without it.")).color(pal().muted_fg));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.key_edit).password(true).desired_width(460.0).hint_text(t("API-Schlüssel einfügen", "Paste API key")));
                    if primary_button(ui, t("Speichern & prüfen", "Save & check")).clicked() {
                        self.lib.settings.api_key = self.key_edit.trim().to_string();
                        save = true;
                        if self.lib.settings.api_key.is_empty() {
                            self.user = None;
                            self.user_msg = t("Abgemeldet", "Signed out").into();
                        } else {
                            self.validate_key();
                        }
                    }
                    if outline_button(ui, t("Schlüssel holen", "Get key")).clicked() {
                        library::open_url("https://www.nexusmods.com/users/myaccount?tab=api%20access");
                    }
                });
                if !self.user_msg.is_empty() {
                    ui.label(RichText::new(&self.user_msg).small().color(pal().secondary_fg));
                }
                ui.add_space(8.0);
                ui.label(RichText::new(t("Ohne Premium lädt Nexus nur über den Knopf \"Mod Manager Download\" auf der Mod-Seite. Damit dieser Knopf diese App öffnet, einmal eintragen:", "Without Premium, Nexus only downloads through the \"Mod Manager Download\" button on the mod page. To make that button open this app, register it once:")).small().color(pal().muted_fg));
                if outline_button(ui, t("Als Nexus-Download-Programm (nxm://) eintragen", "Register as Nexus download program (nxm://)")).clicked() {
                    match library::register_nxm_handler() {
                        Ok(()) => self.toast(t("nxm-Links öffnen jetzt diese App", "nxm links now open this app"), false),
                        Err(e) => self.toast(e, true),
                    }
                }
            });
            settings_card(ui, t("App-Updates", "App updates"), |ui| {
                ui.label(RichText::new(crate::tf!("Installierte Version: {}", "Installed version: {}", VERSION)).color(pal().fg));
                if !self.app_update_msg.is_empty() {
                    ui.label(RichText::new(&self.app_update_msg).small().color(pal().muted_fg));
                }
                ui.horizontal(|ui| {
                    if outline_button(ui, t("🔄 Nach Updates suchen", "🔄 Check for updates")).clicked() {
                        self.check_app_update();
                    }
                    if self.app_update.is_some() && !self.app_updating && primary_button(ui, t("⬆ Jetzt aktualisieren", "⬆ Update now")).clicked() {
                        self.install_app_update();
                    }
                    if outline_button(ui, t("GitHub öffnen ↗", "Open GitHub ↗")).clicked() {
                        library::open_url(updater::REPO_URL);
                    }
                });
            });
            settings_card(ui, t("Mod-Backups", "Mod backups"), |ui| {
                ui.label(RichText::new(t("Sichert alle Mods (Dateien, Namen, An/Aus) als .zip und stellt sie wieder her.", "Saves all mods (files, names, on/off) as a .zip and brings them back.")).color(pal().muted_fg));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, t("💾 Backup erstellen", "💾 Create backup")).clicked() {
                        match self.lib.backup("manual") {
                            Ok(_) => self.toast(t("Backup erstellt", "Backup created"), false),
                            Err(e) => self.toast(crate::tf!("Backup fehlgeschlagen: {}", "Backup failed: {}", e), true),
                        }
                    }
                    if outline_button(ui, t("📁 Backup-Ordner", "📁 Backup folder")).clicked() {
                        let _ = std::fs::create_dir_all(self.lib.backups_dir());
                        library::open_folder(&self.lib.backups_dir());
                    }
                });
                ui.add_space(6.0);
                let mut auto = !self.lib.settings.no_auto_backup;
                setting_row(ui, t("Automatisch sichern vor Updates", "Auto-backup before updates"), t("Vor Mod-Updates, Importen, Wiederherstellen und \"Alle entfernen\".", "Before mod updates, imports, restores and \"Remove all\"."), |ui| {
                    save |= toggle(ui, &mut auto).changed();
                });
                self.lib.settings.no_auto_backup = !auto;
                let mut keep = self.lib.max_backups() as u32;
                setting_row(ui, t("Backups behalten", "Backups to keep"), t("Ältere werden automatisch gelöscht.", "Older ones are deleted automatically."), |ui| {
                    save |= ui.add(egui::Slider::new(&mut keep, 1..=20)).changed();
                });
                self.lib.settings.max_backups = keep;
                let backups = self.lib.backups();
                if backups.is_empty() {
                    ui.label(RichText::new(t("Noch keine Backups.", "No backups yet.")).small().color(pal().muted_fg));
                }
                let (mut restore, mut delete) = (None, None);
                for b in &backups {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} · {} · {}", ago(b.created), fmt_date(&unix_to_iso(b.created)), fmt_size(b.size))).color(pal().fg));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if outline_button(ui, t("Löschen", "Delete")).clicked() {
                                delete = Some(b.path.clone());
                            }
                            if outline_button(ui, t("Wiederherstellen", "Restore")).clicked() {
                                restore = Some(b.path.clone());
                            }
                        });
                    });
                }
                if let Some(p) = delete {
                    let _ = std::fs::remove_file(p);
                }
                if let Some(p) = restore {
                    match self.lib.restore(&p) {
                        Ok(n) => {
                            self.link_local_mods();
                            self.toast(crate::tf!("{} Mods wiederhergestellt", "Restored {} mods", n), false);
                        }
                        Err(e) => self.toast(crate::tf!("Wiederherstellen fehlgeschlagen: {}", "Restore failed: {}", e), true),
                    }
                }
            });
            settings_card(ui, t("Daten", "Data"), |ui| {
                ui.label(RichText::new(crate::tf!("Bibliothek, Downloads und Backups liegen in {}", "Library, downloads and backups are stored in {}", self.lib.data_dir.display())).small().color(pal().muted_fg));
                ui.add_space(4.0);
                setting_row(ui, t("Datenordner", "Data folder"), "", |ui| {
                    if outline_button(ui, t("📁 Öffnen", "📁 Open")).clicked() {
                        library::open_folder(&self.lib.data_dir);
                    }
                });
                setting_row(ui, t("Download-Cache leeren", "Clear download cache"), t("Löscht heruntergeladene Archive. Installierte Mods bleiben.", "Deletes downloaded archives. Installed mods stay."), |ui| {
                    if outline_button(ui, t("Leeren", "Clear")).clicked() {
                        let freed = self.lib.clear_download_cache();
                        self.toast(crate::tf!("{} freigegeben", "{} freed", fmt_size(freed)), false);
                    }
                });
                setting_row(ui, t("Mod-Liste zurücksetzen", "Reset mod list"), t("Vergisst die Liste und liest den Spielordner neu ein. Es wird nichts gelöscht.", "Forgets the list and reads the game folder again. Nothing is deleted."), |ui| {
                    if outline_button(ui, t("Zurücksetzen", "Reset")).clicked() {
                        self.lib.reset_list();
                        self.link_local_mods();
                        self.toast(t("Mod-Liste neu eingelesen", "Mod list read again"), false);
                    }
                });
                setting_row(ui, t("Alle Mods entfernen", "Remove all mods"), t("Löscht alle Mods aus dem Spielordner.", "Deletes every mod from the game folder."), |ui| {
                    if danger_button(ui, t("Alle entfernen", "Remove all")).clicked() {
                        self.confirm_remove_all = true;
                    }
                });
            });
            if save {
                self.lib.save();
            }
        });
    }

    /// Shows a wiki page (title in the Rogue Core namespace, or a full address) inside the app.
    fn open_wiki(&mut self, page: &str) {
        self.wiki_url = if page.starts_with("https://") { page.to_string() } else { nexus::wiki_url(&format!("Rogue Core:{page}")) };
        if page.starts_with("https://") || page == "Main" {
            self.page = Page::WikiView;
            return;
        }
        // Pages open as a short summary first; the full page is one click away.
        self.wiki_title = page.to_string();
        self.page = Page::WikiArticle;
        if !matches!(self.wiki_articles.get(page), Some(Some(Ok(_))) | Some(None)) {
            self.wiki_articles.insert(page.to_string(), None);
            let p = page.to_string();
            self.spawn(move || Msg::WikiArticle(p.clone(), nexus::wiki_article(&p)));
        }
    }

    fn page_wiki_article(&mut self, ui: &mut Ui) {
        let c = pal();
        let title = self.wiki_title.clone();
        ui.horizontal(|ui| {
            if outline_button(ui, t("⬅ Wiki-Übersicht", "⬅ Wiki overview")).clicked() {
                self.page = Page::Wiki;
            }
            ui.label(RichText::new(&title).size(20.0).family(semibold()).color(c.fg));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, t("Im Browser ↗", "In browser ↗")).clicked() {
                    library::open_url(&self.wiki_url);
                }
                if primary_button(ui, t("📖 Ganze Seite öffnen", "📖 Open full page")).clicked() {
                    self.page = Page::WikiView;
                }
            });
        });
        ui.add_space(12.0);
        let a = match self.wiki_articles.get(&title).cloned() {
            Some(Some(Ok(a))) => a,
            Some(Some(Err(e))) => {
                notice(ui, &crate::tf!("Seite nicht ladbar: {}", "Couldn't load the page: {}", e), pal().destructive);
                return;
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(t("Lädt…", "Loading…")).color(c.muted_fg));
                });
                return;
            }
        };
        // A colour per kind of value, so the important numbers stand out at a glance.
        let tint = |k: &str| {
            let k = k.to_lowercase();
            let has = |w: &[&str]| w.iter().any(|x| k.contains(x));
            if has(&["damage", "attack", "bonus"]) {
                Color32::from_rgb(240, 96, 80)
            } else if has(&["ammo", "clip", "magazine", "carried", "amount", "pellet", "bomblet"]) {
                Color32::from_rgb(240, 190, 70)
            } else if has(&["rate", "reload", "speed", "duration", "time"]) {
                Color32::from_rgb(90, 170, 250)
            } else if has(&["health", "armor", "armour"]) {
                Color32::from_rgb(80, 200, 120)
            } else if has(&["type", "family", "slot", "class"]) {
                Color32::from_rgb(190, 130, 250)
            } else {
                c.primary
            }
        };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            card(ui, 18, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if let Some(tex) = a.image.as_deref().and_then(|u| self.thumb(u)) {
                        let [tw, th] = tex.size();
                        let s = (260.0 / tw as f32).min(170.0 / th as f32);
                        let (r, _) = ui.allocate_exact_size(vec2(260.0, 170.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(10), lerp_color(c.card, c.primary, 0.06));
                        egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, egui::Rect::from_center_size(r.center(), vec2(tw as f32 * s, th as f32 * s)));
                        ui.add_space(18.0);
                    }
                    let w = ui.available_width();
                    ui.vertical(|ui| {
                        // Without a width the stat tiles never wrap.
                        ui.set_max_width(w);
                        if let Some(q) = &a.quote {
                            ui.label(RichText::new(shorten(q, 220)).italics().color(c.muted_fg)).on_hover_text(q);
                            ui.add_space(10.0);
                        }
                        // Stats as small coloured tiles.
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            for (k, v) in &a.facts {
                                let col = tint(k);
                                let mut kc = k.chars();
                                let k: String = kc.next().map(|f| f.to_uppercase().chain(kc).collect()).unwrap_or_default();
                                // One widget per tile (a Frame here would shrink instead of wrapping).
                                let mut job = egui::text::LayoutJob::default();
                                job.append(&format!("{k}\n"), 0.0, egui::TextFormat::simple(egui::FontId::proportional(11.0), c.muted_fg));
                                job.append(v, 0.0, egui::TextFormat::simple(egui::FontId::new(16.0, semibold()), col));
                                ui.add(egui::Button::new(job).fill(lerp_color(c.card, col, 0.14)).stroke(Stroke::new(1.0f32, lerp_color(c.border, col, 0.5))).corner_radius(CornerRadius::same(8)).sense(Sense::hover()));
                            }
                        });
                    });
                });
            });
            ui.add_space(12.0);
            // The intro, then each section in its own card (long lists like voice lines start folded).
            let mut sections: Vec<(Option<String>, Vec<nexus::WikiBlock>)> = vec![(None, Vec::new())];
            for b in &a.blocks {
                match b {
                    nexus::WikiBlock::Heading(h) => sections.push((Some(h.clone()), Vec::new())),
                    b => sections.last_mut().unwrap().1.push(b.clone()),
                }
            }
            for (k, (head, blocks)) in sections.iter().enumerate() {
                match head {
                    None => self.wiki_blocks(ui, blocks, &a.icons),
                    Some(h) => {
                        let open = !["voice", "trivia", "history", "patch", "update", "bugs"].iter().any(|w| h.to_lowercase().contains(w));
                        card(ui, 14, |ui| {
                            ui.set_width(ui.available_width());
                            let mut job = egui::text::LayoutJob::default();
                            job.append(&nexus::without_icons(h), 0.0, egui::TextFormat::simple(egui::FontId::new(17.0, semibold()), c.primary));
                            egui::CollapsingHeader::new(job).id_salt(("wiki-sec", &title, k)).default_open(open && !blocks.is_empty()).show(ui, |ui| {
                                self.wiki_icon_row(ui, h, &a.icons, 34.0);
                                self.wiki_blocks(ui, blocks, &a.icons);
                            });
                        });
                    }
                }
                ui.add_space(10.0);
            }
            if a.blocks.is_empty() {
                ui.label(RichText::new(t("Zu dieser Seite gibt es noch keinen Text – die ganze Seite zeigt eventuell Tabellen.", "No text on this page yet – the full page may have tables.")).color(c.muted_fg));
            }
        });
    }

    /// The pictures behind a text's `⟦icon⟧` markers, in a row.
    fn wiki_icon_row(&mut self, ui: &mut Ui, s: &str, icons: &HashMap<String, String>, px: f32) {
        let texs: Vec<egui::TextureHandle> = nexus::icon_names(s).filter_map(|n| icons.get(n)).filter_map(|u| self.thumb(&u.clone())).collect();
        if texs.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            for tex in texs {
                let [w, h] = tex.size();
                let s = (px / w as f32).min(px / h as f32);
                ui.add(egui::Image::new(egui::load::SizedTexture::new(tex.id(), vec2(w as f32 * s, h as f32 * s))));
            }
        });
    }

    /// Wiki text word by word: numbers like "+5" or "35%" in green, elements ("fire", "stun"…)
    /// in their colour with their icon, and the page's own `⟦icon⟧` pictures in place.
    fn wiki_text(&mut self, ui: &mut Ui, s: &str, size: f32, base: Color32, bold: bool, icons: &HashMap<String, String>) {
        let green = Color32::from_rgb(42, 200, 120);
        let font = if bold { egui::FontId::new(size, semibold()) } else { egui::FontId::proportional(size) };
        let s = s.replace('⟦', " ⟦").replace('⟧', "⟧ ");
        let w = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(w);
            ui.spacing_mut().item_spacing = vec2(size * 0.28, 2.0);
            let icon = |me: &mut Self, ui: &mut Ui, url: String| {
                if let Some(tex) = me.thumb(&url) {
                    let [tw, th] = tex.size();
                    let k = (size * 1.25) / tw.max(th) as f32;
                    ui.add(egui::Image::new(egui::load::SizedTexture::new(tex.id(), vec2(tw as f32 * k, th as f32 * k))));
                }
            };
            for word in s.split_whitespace() {
                if let Some(name) = word.strip_prefix('⟦').and_then(|x| x.strip_suffix('⟧')) {
                    if let Some(u) = icons.get(name) {
                        icon(self, ui, u.clone());
                    }
                    continue;
                }
                let num = word.chars().any(|ch| ch.is_ascii_digit()) && (word.starts_with(['+', '-', '×', 'x']) || word.starts_with(|ch: char| ch.is_ascii_digit()));
                let color = match nexus::element(word) {
                    Some((rgb, file)) => {
                        if !file.is_empty() {
                            icon(self, ui, nexus::file_url(file));
                        }
                        Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                    }
                    None if num => green,
                    None => base,
                };
                ui.label(RichText::new(word).font(font.clone()).color(color));
            }
        });
    }

    /// Wiki text, tables, lists and pictures.
    fn wiki_blocks(&mut self, ui: &mut Ui, blocks: &[nexus::WikiBlock], icons: &HashMap<String, String>) {
        let c = pal();
        let green = Color32::from_rgb(42, 200, 120);
        let text = |me: &mut Self, ui: &mut Ui, s: &str, size: f32, base: Color32, bold: bool| me.wiki_text(ui, s, size, base, bold, icons);
        let mut i = 0;
        while i < blocks.len() {
            match &blocks[i] {
                nexus::WikiBlock::Heading(_) => {}
                nexus::WikiBlock::Text(s) => {
                    text(self, ui, s, 15.0, c.fg, false);
                    ui.add_space(6.0);
                }
                nexus::WikiBlock::Bullet(_) => {
                    // A run of short bullets shows as chips, long ones as a list.
                    let run: Vec<&String> = blocks[i..].iter().map_while(|b| if let nexus::WikiBlock::Bullet(s) = b { Some(s) } else { None }).collect();
                    i += run.len() - 1;
                    if run.iter().all(|s| s.chars().count() < 48) {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for s in &run {
                                ui.add(egui::Button::new(RichText::new(nexus::without_icons(s)).color(green)).fill(lerp_color(c.card, green, 0.16)).stroke(Stroke::NONE).corner_radius(CornerRadius::same(6)).sense(Sense::hover()));
                            }
                        });
                    } else {
                        for s in &run {
                            text(self, ui, &format!("•  {s}"), 14.0, c.fg, false);
                        }
                    }
                    ui.add_space(6.0);
                }
                nexus::WikiBlock::Table(rows) => {
                    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                    let w = (ui.available_width() - 12.0 * cols as f32) / cols as f32;
                    egui::Frame::new().stroke(Stroke::new(1.0f32, c.border)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                        egui::Grid::new(ui.id().with(("wiki-table", i))).striped(true).min_col_width(w).max_col_width(w).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                            for (r, row) in rows.iter().enumerate() {
                                // A one-cell row in a wider table is a title.
                                let title = row.len() == 1 && cols > 1;
                                for cell in row {
                                    ui.vertical(|ui| {
                                        // Grid cells don't limit their width themselves; text wraps at this.
                                        ui.set_max_width(w);
                                        self.wiki_icon_row(ui, cell, icons, 30.0);
                                        text(self, ui, &nexus::without_icons(cell), if title { 16.0 } else { 14.0 }, if r == 0 || title { c.primary } else { c.fg }, r == 0 || title);
                                    });
                                }
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(8.0);
                }
                nexus::WikiBlock::Images(pics) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                        for (url, caption) in pics {
                            let tex = self.thumb(url);
                            ui.allocate_ui(vec2(220.0, 180.0), |ui| {
                                ui.vertical(|ui| {
                                    let (r, _) = ui.allocate_exact_size(vec2(220.0, 140.0), Sense::hover());
                                    ui.painter().rect_filled(r, CornerRadius::same(8), lerp_color(c.card, c.primary, 0.05));
                                    if let Some(tex) = tex {
                                        let [tw, th] = tex.size();
                                        let s = (210.0 / tw as f32).min(130.0 / th as f32);
                                        egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, egui::Rect::from_center_size(r.center(), vec2(tw as f32 * s, th as f32 * s)));
                                    }
                                    ui.label(RichText::new(shorten(caption, 60)).small().color(c.muted_fg));
                                });
                            });
                        }
                    });
                    ui.add_space(6.0);
                }
            }
            i += 1;
        }
    }

    fn page_wiki(&mut self, ui: &mut Ui) {
        if self.wiki_results.is_none() {
            self.wiki_results = Some(None);
            self.spawn(|| Msg::Wiki(nexus::wiki_index()));
        }
        let idx = match self.wiki_results.clone() {
            Some(Some(Ok(idx))) => Some(idx),
            Some(Some(Err(e))) => {
                notice(ui, &crate::tf!("Wiki nicht erreichbar: {}", "Couldn't reach the wiki: {}", e), pal().destructive);
                if outline_button(ui, t("Erneut versuchen", "Try again")).clicked() {
                    self.wiki_results = None;
                }
                return;
            }
            _ => None,
        };
        let total = idx.as_ref().map_or(0, |i| i.classes.len() + i.basics.len() + i.equipment.len() + i.creatures.len() + i.other.len());
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Hero: logo, title, search and the main page.
            let c = pal();
            egui::Frame::new()
                .fill(lerp_color(c.card, c.primary, 0.08))
                .stroke(Stroke::new(1.0f32, lerp_color(c.border, c.primary, 0.35)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(22))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add(egui::Image::new(egui::load::SizedTexture::new(self.logo.id(), vec2(72.0, 72.0))));
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Rogue Core Wiki").size(26.0).family(semibold()).color(c.fg));
                            ui.label(RichText::new(t("Klassen, Waffen, Gegner und alles Wissen zu Deep Rock Galactic: Rogue Core – direkt hier in der App.", "Classes, weapons, enemies and everything about Deep Rock Galactic: Rogue Core – right here in the app.")).color(c.muted_fg));
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if total > 0 {
                                    pill(ui, &crate::tf!("{} Seiten", "{} pages", total), c.secondary, c.secondary_fg);
                                }
                                pill(ui, "deeprockgalactic.wiki.gg", c.secondary, c.muted_fg);
                            });
                        });
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if primary_button(ui, t("📖 Hauptseite", "📖 Main page")).clicked() {
                                self.open_wiki("Main");
                            }
                            if tab_button(ui, "🔄", false).on_hover_text(t("Seitenliste neu laden", "Reload the page list")).clicked() {
                                self.wiki_results = None;
                            }
                        });
                    });
                    ui.add_space(14.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.wiki_query)
                            .hint_text(format!("🔍 {}", t("Seite finden, z. B. Trident, Spotter, Boomtick…", "Find a page, e.g. Trident, Spotter, Boomtick…")))
                            .desired_width(f32::INFINITY)
                            .font(egui::FontId::proportional(16.0))
                            .margin(Margin::symmetric(12, 10)),
                    );
                    // Ready to type as soon as the wiki opens.
                    if std::mem::take(&mut self.wiki_focus) {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let q = self.wiki_query.trim().to_lowercase();
                        let first = idx.as_ref().and_then(|i| [&i.classes, &i.basics, &i.equipment, &i.creatures, &i.other].into_iter().flatten().find(|p| p.to_lowercase().contains(&q)).cloned());
                        if let Some(p) = first.filter(|_| !q.is_empty()) {
                            self.open_wiki(&p);
                        }
                    }
                });
            ui.add_space(16.0);
            let Some(idx) = idx else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(t("Lade Seitenliste…", "Loading the page list…")).color(c.muted_fg));
                });
                return;
            };
            let sections: [(&str, &str, &str, &Vec<String>); 4] = [
                ("📘", "Spielwissen", "Game basics", &idx.basics),
                ("🔫", "Waffen & Ausrüstung", "Weapons & equipment", &idx.equipment),
                ("👾", "Gegner", "Enemies", &idx.creatures),
                ("📄", "Weitere Seiten", "More pages", &idx.other),
            ];
            let q = self.wiki_query.trim().to_lowercase();
            if !q.is_empty() {
                let mut found = 0;
                section_title(ui, t("Treffer", "Results"));
                for (icon, de, en, pages) in std::iter::once(("👷", "Klassen", "Classes", &idx.classes)).chain(sections) {
                    let hits: Vec<&String> = pages.iter().filter(|p| p.to_lowercase().contains(&q)).collect();
                    if hits.is_empty() {
                        continue;
                    }
                    found += hits.len();
                    ui.label(RichText::new(format!("{icon}  {}", if is_english() { en } else { de })).color(c.muted_fg));
                    ui.add_space(4.0);
                    let hits: Vec<String> = hits.into_iter().cloned().collect();
                    let icons: Vec<Option<String>> = hits
                        .iter()
                        .map(|p| if idx.classes.contains(p) { Some(format!("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/Icon_Character_{p}.png")) } else { idx.icons.get(p).cloned() })
                        .collect();
                    self.wiki_tiles(ui, &hits, &icons, 150.0, 124.0, 60.0);
                    ui.add_space(8.0);
                }
                if found == 0 {
                    ui.label(RichText::new(t("Keine Seite mit diesem Namen.", "No page with that name.")).color(c.muted_fg));
                }
                return;
            }
            // Classes as big tiles with their icons from the wiki.
            section_title(ui, t("👷  Klassen", "👷  Classes"));
            let icons: Vec<Option<String>> = idx.classes.iter().map(|n| Some(format!("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/Icon_Character_{n}.png"))).collect();
            self.wiki_tiles(ui, &idx.classes, &icons, 172.0, 150.0, 84.0);
            ui.add_space(14.0);
            for (icon, de, en, pages) in sections {
                if pages.is_empty() {
                    continue;
                }
                let more = de == "Weitere Seiten";
                card(ui, 16, |ui| {
                    ui.horizontal(|ui| {
                        let (bar, _) = ui.allocate_exact_size(vec2(4.0, 22.0), Sense::hover());
                        ui.painter().rect_filled(bar, CornerRadius::same(2), c.primary);
                        ui.label(RichText::new(format!("{icon}  {}", if is_english() { en } else { de })).size(17.0).family(semibold()).color(c.fg));
                        pill(ui, &pages.len().to_string(), c.secondary, c.muted_fg);
                    });
                    ui.add_space(8.0);
                    let refs: Vec<&String> = pages.iter().collect();
                    if de == "Waffen & Ausrüstung" && !idx.gear.is_empty() {
                        // The wiki's own groups, then whatever isn't in one.
                        let rest: Vec<String> = pages.iter().filter(|p| !idx.gear.iter().any(|(_, g)| g.contains(p))).cloned().collect();
                        for (head, group) in idx.gear.iter().map(|(h, g)| (h.as_str(), g)).chain((!rest.is_empty()).then_some(("More", &rest))) {
                            let name = match head {
                                "Weapons" => t("Waffen", "Weapons"),
                                "Support Tools" => t("Unterstützung", "Support tools"),
                                "Grenades" => t("Granaten", "Grenades"),
                                "Common Tools" => t("Standardwerkzeuge", "Common tools"),
                                "Robots" => t("Roboter", "Robots"),
                                "More" => t("Weitere", "More"),
                                h => h,
                            };
                            ui.label(RichText::new(format!("{name}  ·  {}", group.len())).family(semibold()).color(c.muted_fg));
                            ui.add_space(4.0);
                            let icons: Vec<Option<String>> = group.iter().map(|p| idx.icons.get(p).cloned()).collect();
                            self.wiki_tiles(ui, group, &icons, 150.0, 124.0, 60.0);
                            ui.add_space(10.0);
                        }
                    } else if de == "Waffen & Ausrüstung" || de == "Gegner" {
                        let icons: Vec<Option<String>> = pages.iter().map(|p| idx.icons.get(p).cloned()).collect();
                        self.wiki_tiles(ui, pages, &icons, 150.0, 124.0, 60.0);
                    } else if more {
                        egui::CollapsingHeader::new(RichText::new(t("Anzeigen", "Show")).color(c.muted_fg)).id_salt("wiki-more").show(ui, |ui| self.wiki_chips(ui, &refs));
                    } else {
                        self.wiki_chips(ui, &refs);
                    }
                });
                ui.add_space(12.0);
            }
        });
    }

    /// Pages as tiles with their picture from the wiki (initials while it loads or if there is none).
    fn wiki_tiles(&mut self, ui: &mut Ui, pages: &[String], icons: &[Option<String>], w: f32, h: f32, img: f32) {
        let c = pal();
        grid(ui, pages.len(), w, h, |ui, i| {
            let name = &pages[i];
            let rect = ui.max_rect();
            let resp = ui.interact(rect, ui.id().with(("wiki-tile", name)), Sense::click());
            card_frame(ui, rect, &resp);
            let area = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 12.0 + img / 2.0), vec2(img, img));
            match icons.get(i).cloned().flatten().and_then(|u| self.thumb(&u)) {
                Some(tex) => {
                    // Keep the picture's shape inside the square.
                    let [tw, th] = tex.size();
                    let scale = (img / tw as f32).min(img / th as f32);
                    let r = egui::Rect::from_center_size(area.center(), vec2(tw as f32 * scale, th as f32 * scale));
                    egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, r);
                }
                None => {
                    ui.painter().circle_filled(area.center(), img * 0.42, c.secondary);
                    let initials: String = name.split_whitespace().filter_map(|w| w.trim_matches('"').chars().next()).take(2).collect::<String>().to_uppercase();
                    ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, initials, egui::FontId::proportional(img * 0.32), c.secondary_fg);
                }
            }
            let text = egui::Rect::from_min_max(egui::pos2(rect.left() + 6.0, area.bottom() + 4.0), egui::pos2(rect.right() - 6.0, rect.bottom() - 4.0));
            let galley = ui.painter().layout(name.clone(), egui::FontId::new(13.0, semibold()), c.fg, text.width());
            let pos = egui::pos2(text.center().x - galley.size().x / 2.0, text.top() + (text.height() - galley.size().y).max(0.0) / 2.0);
            ui.painter().galley(pos, galley, c.fg);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked() {
                self.open_wiki(name);
            }
        });
    }

    fn wiki_chips(&mut self, ui: &mut Ui, pages: &[&String]) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for p in pages {
                if outline_button(ui, p).clicked() {
                    self.open_wiki(p);
                }
            }
        });
    }

    /// A wiki page in the app's own browser view; the view itself is placed by `place_webview`.
    fn page_wiki_view(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if outline_button(ui, t("⬅ Wiki-Übersicht", "⬅ Wiki overview")).clicked() {
                self.page = Page::Wiki;
            }
            let title = self.wiki_url.rsplit('/').next().unwrap_or("").replace('_', " ").replace("Rogue Core:", "").replace("%22", "\"");
            ui.label(RichText::new(title).size(18.0).family(semibold()).color(pal().fg));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, t("Im Browser öffnen ↗", "Open in browser ↗")).clicked() {
                    let url = self.webview.as_ref().and_then(|v| v.url().ok()).unwrap_or_else(|| self.wiki_url.clone());
                    library::open_url(&url);
                }
            });
        });
        ui.add_space(10.0);
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(RADIUS), pal().card);
        match &self.webview_err {
            Some(e) => {
                let msg = crate::tf!("Die Seite kann hier nicht angezeigt werden ({}). Öffne sie im Browser.", "This page can't be shown here ({}). Open it in your browser.", e);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(14.0), pal().muted_fg);
            }
            None => {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, t("Lädt…", "Loading…"), egui::FontId::proportional(14.0), pal().muted_fg);
                self.webview_rect = Some(rect);
            }
        }
    }

    /// Creates the browser view on first use, keeps it on the wiki page's area, and hides it elsewhere.
    fn place_webview(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(rect) = self.webview_rect.filter(|_| self.mode == Mode::Normal) else {
            if let (Some(v), Some(_)) = (&self.webview, self.webview_bounds) {
                let _ = v.set_visible(false);
                // A hidden browser view keeps the keyboard otherwise, and nothing in the app could be typed into.
                let _ = v.focus_parent();
            }
            self.webview_bounds = None;
            return;
        };
        let ppp = ctx.pixels_per_point();
        let bounds = wry::Rect {
            position: wry::dpi::PhysicalPosition::new((rect.left() * ppp) as i32, (rect.top() * ppp) as i32).into(),
            size: wry::dpi::PhysicalSize::new((rect.width() * ppp) as u32, (rect.height() * ppp) as u32).into(),
        };
        if self.webview.is_none() {
            let web_ctx = self.web_ctx.get_or_insert_with(|| wry::WebContext::new(Some(self.lib.data_dir.join("webview"))));
            let (tx, ectx) = (self.tx.clone(), self.ctx.clone());
            let built = wry::WebViewBuilder::new_with_web_context(web_ctx)
                .with_url(&self.wiki_url)
                // The browser view takes the mouse's side buttons; hand them to the app's back/forward.
                .with_initialization_script("for (const t of ['mousedown','mouseup']) window.addEventListener(t, e => { if (e.button === 3 || e.button === 4) { e.preventDefault(); e.stopPropagation(); if (t === 'mouseup') window.ipc.postMessage(e.button === 3 ? 'back' : 'forward'); } }, true);")
                .with_ipc_handler(move |req| {
                    let _ = tx.send(Msg::Nav(req.body() == "back"));
                    ectx.request_repaint();
                })
                .with_bounds(bounds)
                .with_background_color((17, 15, 14, 255))
                .build_as_child(frame);
            match built {
                Ok(v) => {
                    self.webview = Some(v);
                    self.wiki_loaded = self.wiki_url.clone();
                    self.webview_bounds = Some(rect);
                }
                Err(e) => {
                    self.webview_err = Some(e.to_string());
                    return;
                }
            }
        }
        let Some(v) = &self.webview else { return };
        if self.webview_bounds != Some(rect) {
            let _ = v.set_bounds(bounds);
            self.webview_bounds = Some(rect);
        }
        let _ = v.set_visible(true);
        if self.wiki_loaded != self.wiki_url {
            let _ = v.load_url(&self.wiki_url);
            self.wiki_loaded = self.wiki_url.clone();
        }
    }

    fn save_backup_dir(&self) -> PathBuf {
        self.lib.data_dir.join("save-backups")
    }

    fn load_save(&mut self) {
        let r = save::find(&self.lib.settings.game_dir)
            .ok_or_else(|| t("Kein Spielstand gefunden (RogueCore\\Saved\\SaveGames\\<SteamID>_Player.sav). Ist der Spielordner richtig und wurde das Spiel schon gespielt?", "No save found (RogueCore\\Saved\\SaveGames\\<SteamID>_Player.sav). Is the game folder right and has the game been played?").to_string())
            .and_then(|p| save::load(&p));
        if let Ok(s) = &r {
            self.save_levels = s.classes.iter().map(|c| save::level_for_xp(c.xp)).collect();
            self.save_asc = s.classes.iter().map(|c| c.ascensions).collect();
            self.save_merits = s.merits.unwrap_or(0);
            self.save_chips = s.chips.unwrap_or(0);
            self.save_enh_nodes = s.enhancements.clone();
            self.save_troph = s.trophies.clone();
            self.save_cos = s.cosmetics.clone();
        }
        self.save_enh = false;
        self.save_sum = Some(r);
    }

    fn page_save(&mut self, ui: &mut Ui) {
        if self.save_sum.is_none() {
            self.load_save();
        }
        self.page_header(ui, t("Spielstand", "Save file"), None, t("Freischalten und leveln – direkt im Spielstand", "Unlock and level up – right in the save file"), |s, ui| {
            if outline_button(ui, t("🔄 Neu laden", "🔄 Reload")).clicked() {
                s.load_save();
            }
            if outline_button(ui, t("📁 Sicherungen", "📁 Backups")).clicked() {
                let _ = std::fs::create_dir_all(s.save_backup_dir());
                library::open_folder(&s.save_backup_dir());
            }
        });
        let sum = match self.save_sum.clone() {
            Some(Ok(s)) => s,
            Some(Err(e)) => {
                notice(ui, &e, pal().destructive);
                return;
            }
            None => return,
        };
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        // Screenshots of further-down parts: --scroll <px>.
        if let Some(y) = std::env::args().skip_while(|a| a != "--scroll").nth(1).and_then(|y| y.parse().ok()).filter(|_| self.mode == Mode::Screenshot) {
            area = area.vertical_scroll_offset(y);
        }
        area.show(ui, |ui| {
            notice(ui, t("Spiel vorher schließen. Vor jedem Speichern legt die App eine Sicherung an; unten lässt sie sich zurückspielen. Auf öffentlichen Servern auf eigene Verantwortung.", "Close the game first. The app backs the save up before every change; you can put it back below. Use on public lobbies at your own risk."), pal().secondary);
            ui.add_space(10.0);
            card(ui, 16, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(t("⭐ 100 % – alles freischalten", "⭐ 100 % – unlock everything")).size(16.0).family(semibold()).color(pal().fg));
                        ui.label(RichText::new(t("Alle Kosmetik, alle Verbesserungen und jede Klasse auf ihr Höchstlevel. Danach unten speichern.", "All cosmetics, all enhancements and every class at its highest level. Then save below.")).color(pal().muted_fg));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, t("Auswählen", "Select")).clicked() {
                            if self.save_cos.is_some() {
                                self.save_cos = Some([save::sheet_ids(0), save::sheet_ids(1)]);
                            }
                            self.save_enh = true;
                            self.save_levels = self.save_asc.iter().map(|a| save::max_level(*a)).collect();
                            if self.save_troph.is_some() {
                                self.save_troph = Some(all_trophies());
                            }
                        }
                    });
                });
            });
            ui.add_space(10.0);
            settings_card(ui, t("Freischalten", "Unlock"), |ui| {
                let enh = crate::tf!("Jetzt: {}/{} gekauft", "Now: {}/{} bought", sum.enhancements.len(), save::ENHANCEMENT_NODES.len());
                setting_row(ui, t("Alle Verbesserungen", "All enhancements"), &enh, |ui| {
                    toggle(ui, &mut self.save_enh);
                });
                match sum.merits {
                    Some(m) => setting_row(ui, t("Merits", "Merits"), &crate::tf!("Jetzt: {}", "Now: {}", m), |ui| {
                        ui.add(egui::DragValue::new(&mut self.save_merits).range(0..=9_999_999).speed(50));
                    }),
                    None => setting_row(ui, t("Merits", "Merits"), t("Noch keine Merits im Spielstand – spiele einmal eine Runde.", "No merits in the save yet – play one run first."), |_| {}),
                }
                match sum.chips {
                    Some(m) => setting_row(ui, t("Verbesserungs-Chips", "Enhancement chips"), &crate::tf!("Jetzt: {} · damit schaltest du im Spiel einzelne Verbesserungen selbst frei", "Now: {} · unlock single enhancements yourself in the game with them", m), |ui| {
                        ui.add(egui::DragValue::new(&mut self.save_chips).range(0..=999_999).speed(1));
                    }),
                    None => setting_row(ui, t("Verbesserungs-Chips", "Enhancement chips"), t("Noch keine Chips im Spielstand – spiele einmal eine Runde.", "No chips in the save yet – play one run first."), |_| {}),
                }
            });
            settings_card(ui, t("Klassen: Level und Aufstieg", "Classes: level and ascension"), |ui| {
                ui.label(RichText::new(t("Das Höchstlevel hängt vom Aufstieg ab (0–15 Aufstiege, Level 15 bis 30).", "The highest level depends on ascension (0–15 ascensions, level 15 to 30).")).small().color(pal().muted_fg));
                ui.add_space(6.0);
                for (i, c) in sum.classes.iter().enumerate() {
                    let now = save::level_for_xp(c.xp);
                    let desc = crate::tf!("Jetzt: Level {} · Aufstieg {}", "Now: level {} · ascension {}", now, c.ascensions);
                    setting_row(ui, c.name, &desc, |ui| {
                        let max = save::max_level(self.save_asc[i]);
                        if outline_button(ui, "Max").clicked() {
                            self.save_levels[i] = max;
                        }
                        ui.add(egui::Slider::new(&mut self.save_levels[i], 1..=max).text(t("Level", "Level")));
                        ui.add_space(8.0);
                        if ui.add(egui::Slider::new(&mut self.save_asc[i], 0..=15).text(t("Aufstieg", "Ascension"))).changed() {
                            self.save_levels[i] = self.save_levels[i].min(save::max_level(self.save_asc[i]));
                        }
                    });
                }
            });
            self.enhancement_card(ui, &sum);
            self.cosmetics_card(ui, &sum);
            self.trophy_card(ui, &sum);
            let levels: Vec<Option<u32>> = sum.classes.iter().zip(&self.save_levels).map(|(c, l)| (*l != save::level_for_xp(c.xp)).then_some(*l)).collect();
            let ascensions: Vec<Option<u32>> = sum.classes.iter().zip(&self.save_asc).map(|(c, a)| (*a != c.ascensions).then_some(*a)).collect();
            let merits = (sum.merits.is_some() && Some(self.save_merits) != sum.merits).then_some(self.save_merits);
            let sorted = |c: &Option<[Vec<i32>; 2]>| c.clone().map(|mut c| c.each_mut().map(|v| { v.sort(); v.clone() }));
            let cosmetics = (sorted(&self.save_cos) != sorted(&sum.cosmetics)).then(|| self.save_cos.clone()).flatten();
            let chips = (sum.chips.is_some() && Some(self.save_chips) != sum.chips).then_some(self.save_chips);
            let set = |v: &Option<Vec<(i64, String)>>| v.clone().map(|mut v| {
                v.sort();
                v.dedup();
                v
            });
            let trophies = (set(&self.save_troph) != set(&sum.trophies)).then(|| self.save_troph.clone()).flatten();
            let mut a = self.save_enh_nodes.clone();
            let mut b = sum.enhancements.clone();
            a.sort();
            b.sort();
            let enh_nodes = (a != b).then_some(a);
            let changes = cosmetics.is_some() || self.save_enh || enh_nodes.is_some() || merits.is_some() || chips.is_some() || trophies.is_some() || levels.iter().chain(&ascensions).any(Option::is_some);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(changes, |ui| {
                    if primary_button(ui, t("💾 Änderungen speichern", "💾 Save changes")).clicked() {
                        let plan = save::Plan { cosmetics, all_enhancements: self.save_enh, enh_nodes, levels, ascensions, merits, chips, trophies };
                        match save::write(&sum.path, &self.save_backup_dir(), &plan) {
                            Ok(_) => {
                                self.toast(t("Spielstand gespeichert (Sicherung angelegt)", "Save written (backup made)"), false);
                                self.load_save();
                            }
                            Err(e) => self.toast(e, true),
                        }
                    }
                });
                if !changes {
                    ui.label(RichText::new(t("Nichts ausgewählt.", "Nothing selected.")).small().color(pal().muted_fg));
                }
            });
            ui.add_space(14.0);
            settings_card(ui, t("Sicherungen", "Backups"), |ui| {
                let backups = save::backups(&self.save_backup_dir());
                if backups.is_empty() {
                    ui.label(RichText::new(t("Noch keine – die erste entsteht beim ersten Speichern.", "None yet – the first is made on the first save.")).small().color(pal().muted_fg));
                }
                let mut restore = None;
                for b in backups.iter().take(10) {
                    ui.horizontal(|ui| {
                        let secs = b.file_stem().and_then(|s| s.to_string_lossy().rsplit('-').next().and_then(|x| x.parse::<u64>().ok())).unwrap_or(0);
                        ui.label(RichText::new(format!("{} · {}", ago(secs), fmt_date(&unix_to_iso(secs)))).color(pal().fg));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if outline_button(ui, t("Zurückspielen", "Restore")).clicked() {
                                restore = Some(b.clone());
                            }
                        });
                    });
                }
                if let Some(b) = restore {
                    match save::restore(&b, &sum.path) {
                        Ok(()) => {
                            self.toast(t("Sicherung zurückgespielt", "Backup restored"), false);
                            self.load_save();
                        }
                        Err(e) => self.toast(e, true),
                    }
                }
            });
        });
    }

    fn page_runs(&mut self, ui: &mut Ui) {
        if self.runs.is_none() {
            self.runs = Some(save::find(&self.lib.settings.game_dir).ok_or_else(|| t("Kein Spielstand gefunden – ist der Spielordner richtig?", "No save found – is the game folder right?").to_string()).and_then(|p| save::runs(&p)));
        }
        self.page_header(ui, t("Run-Verlauf", "Run history"), None, t("Deine letzten Runs – direkt aus dem Spielstand", "Your recent runs – straight from the save"), |s, ui| {
            if outline_button(ui, t("🔄 Neu laden", "🔄 Reload")).clicked() {
                s.runs = None;
            }
        });
        let runs = match self.runs.clone() {
            Some(Ok(r)) => r,
            Some(Err(e)) => {
                notice(ui, &e, pal().destructive);
                return;
            }
            None => return,
        };
        if runs.is_empty() {
            empty_state(ui, t("Noch keine Runs", "No runs yet"), t("Spiel einen Run – danach erscheint er hier.", "Play a run – it shows up here afterwards."));
            return;
        }
        let c = pal();
        let (green, red) = (Color32::from_rgb(70, 200, 120), Color32::from_rgb(235, 90, 80));
        let time = |s: i64| format!("{}:{:02}", s / 60, s % 60);
        let class_icon = |n: &str| format!("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/Icon_Character_{n}.png");
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Totals across the runs as big tiles.
            let wins = runs.iter().filter(|r| r.success).count();
            let mut fav: Vec<(&str, usize)> = save::CLASSES.iter().map(|(_, n)| (*n, runs.iter().filter(|r| r.class == *n).count())).collect();
            fav.sort_by(|a, b| b.1.cmp(&a.1));
            let tiles = [
                (t("Runs", "Runs"), runs.len().to_string(), c.primary),
                (t("Geschafft", "Won"), format!("{} %", wins * 100 / runs.len()), green),
                (t("Kills", "Kills"), short_num(runs.iter().map(|r| r.kills.max(0) as u64).sum()), red),
                (t("Spielzeit", "Play time"), format!("{} h {} min", runs.iter().map(|r| r.secs).sum::<i64>() / 3600, runs.iter().map(|r| r.secs).sum::<i64>() / 60 % 60), Color32::from_rgb(90, 170, 250)),
                (t("Lieblingsklasse", "Favourite class"), fav[0].0.to_string(), Color32::from_rgb(190, 130, 250)),
            ];
            grid(ui, tiles.len(), 190.0, 84.0, |ui, i| {
                let (label, value, col) = &tiles[i];
                let r = ui.max_rect();
                ui.painter().rect(r, CornerRadius::same(12), lerp_color(c.card, *col, 0.10), Stroke::new(1.0f32, lerp_color(c.border, *col, 0.45)), egui::StrokeKind::Inside);
                ui.painter().text(r.left_top() + vec2(14.0, 14.0), egui::Align2::LEFT_TOP, *label, egui::FontId::proportional(12.0), c.muted_fg);
                ui.painter().text(r.left_bottom() + vec2(14.0, -14.0), egui::Align2::LEFT_BOTTOM, value, egui::FontId::new(24.0, semibold()), *col);
            });
            ui.add_space(14.0);
            let now = ui.input(|i| i.time);
            for (k, run) in runs.iter().enumerate() {
                let col = if run.success { green } else { red };
                // Cards fade and slide in one after another when the page opens.
                let appear = ((now - self.page_since - k.min(12) as f64 * 0.045) / 0.3).clamp(0.0, 1.0) as f32;
                if appear < 1.0 {
                    ui.ctx().request_repaint();
                }
                let id = egui::Id::new(("run-card", k));
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, self.run_open == Some(k));
                let openness = state.openness(ui.ctx());
                ui.add_space((1.0 - appear) * 14.0);
                let resp = ui.scope(|ui| {
                    ui.set_opacity(appear);
                    egui::Frame::new()
                    .fill(c.card)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin { left: 20, right: 16, top: 12, bottom: 12 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            // Class picture on a soft disc in the result's colour.
                            let (disc, _) = ui.allocate_exact_size(vec2(60.0, 60.0), Sense::hover());
                            ui.painter().circle_filled(disc.center(), 29.0, lerp_color(c.card, col, 0.14));
                            if let Some(tex) = self.thumb(&class_icon(&run.class)) {
                                let [tw, th] = tex.size();
                                let s = 50.0 / tw.max(th) as f32;
                                egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, egui::Rect::from_center_size(disc.center(), vec2(tw as f32 * s, th as f32 * s)));
                            }
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(if run.success { t("✔ Geschafft", "✔ Won") } else { t("✖ Gescheitert", "✖ Failed") }).size(17.0).family(semibold()).color(col));
                                    ui.label(RichText::new(format!("{} · {}", run.class, fmt_date(&run.date))).color(c.muted_fg));
                                });
                                ui.horizontal(|ui| {
                                    for (txt, chip) in [(&run.difficulty, Color32::from_rgb(240, 190, 70)), (&run.hazard, red), (&run.depth, Color32::from_rgb(90, 170, 250))] {
                                        if !txt.is_empty() {
                                            pill(ui, txt, lerp_color(c.card, chip, 0.18), chip);
                                        }
                                    }
                                    if run.players.len() > 1 {
                                        pill(ui, &crate::tf!("{} Spieler", "{} players", run.players.len()), c.secondary, c.secondary_fg);
                                    }
                                });
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // A chevron that turns as the card opens.
                                let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                egui::collapsing_header::paint_default_icon(ui, openness, &resp.with_new_rect(r));
                                ui.add_space(8.0);
                                for (label, value) in [
                                    (t("Tode", "Deaths"), run.deaths.to_string()),
                                    (t("Schaden", "Damage"), short_num(run.damage as u64)),
                                    (t("Kills", "Kills"), run.kills.to_string()),
                                    (t("Stufen", "Stages"), run.stages.to_string()),
                                    (t("Zeit", "Time"), time(run.secs)),
                                ] {
                                    ui.add_space(18.0);
                                    // One label per stat (nested layouts get squeezed here).
                                    let mut job = egui::text::LayoutJob::default();
                                    job.append(&format!("{label}\n"), 0.0, egui::TextFormat::simple(egui::FontId::proportional(11.0), c.muted_fg));
                                    job.append(&value, 0.0, egui::TextFormat::simple(egui::FontId::new(17.0, semibold()), c.fg));
                                    ui.label(job);
                                }
                            });
                        });
                        // The details slide open (egui animates the height).
                        state.show_body_unindented(ui, |ui| {
                            ui.add_space(10.0);
                            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                            ui.painter().rect_filled(line, 0.0, c.border);
                            ui.add_space(10.0);
                            self.run_details(ui, run);
                        });
                    })
                    .response
                });
                let r = resp.inner.rect;
                // Border and left strip, brighter while the pointer is over the card.
                let hover = ui.ctx().animate_bool_with_time(id.with("hover"), ui.rect_contains_pointer(r), 0.15);
                let glow = (hover * 0.5 + openness * 0.4).min(1.0);
                ui.painter().rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0 + glow, lerp_color(c.border, col, glow).gamma_multiply(appear)), egui::StrokeKind::Inside);
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(5.0, r.height())), CornerRadius { nw: 14, sw: 14, ne: 0, se: 0 }, col.gamma_multiply(appear));
                // Clicks on the header row only, so the details stay usable.
                let head = egui::Rect::from_min_max(r.min, egui::pos2(r.max.x, r.min.y + 84.0));
                if ui.interact(head, id.with("click"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    state.toggle(ui);
                }
                state.store(ui.ctx());
                ui.add_space(10.0);
            }
        });
    }

    /// Every player's numbers side by side, painted as one table: kills and damage with bars
    /// against the team's best, the save's owner highlighted, a crown on the top damage dealer.
    fn run_team(&mut self, ui: &mut Ui, run: &save::Run) {
        let c = pal();
        let w = ui.available_width();
        let red = Color32::from_rgb(235, 90, 80);
        let gold = Color32::from_rgb(240, 190, 70);
        let blue = Color32::from_rgb(90, 170, 250);
        let max_k = run.players.iter().map(|p| p.kills).max().unwrap_or(1).max(1) as f32;
        let max_d = run.players.iter().map(|p| p.damage).fold(1.0, f64::max) as f32;
        let mvp = (run.players.len() > 1).then(|| run.players.iter().enumerate().max_by(|a, b| a.1.damage.total_cmp(&b.1.damage)).map(|x| x.0)).flatten();
        // Column starts as a share of the width.
        let cols: [(&str, f32); 8] = [
            (t("Spieler", "Player"), 0.0),
            (t("Level", "Level"), 0.30),
            (t("Kills", "Kills"), 0.38),
            (t("Schaden", "Damage"), 0.53),
            (t("Belebt", "Revives"), 0.70),
            (t("Tode", "Deaths"), 0.78),
            (t("Mineralien", "Minerals"), 0.85),
            (t("Geheilt", "Healed"), 0.93),
        ];
        let (head, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        for (label, x) in cols {
            ui.painter().text(head.left_center() + vec2(12.0 + x * (w - 24.0), 0.0), egui::Align2::LEFT_CENTER, label.to_uppercase(), egui::FontId::proportional(10.5), c.muted_fg);
        }
        ui.add_space(2.0);
        for (i, p) in run.players.iter().enumerate() {
            let (row, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
            let hover = ui.ctx().animate_bool_with_time(ui.id().with(("team-row", i)), resp.hovered(), 0.12);
            let base = if p.me { lerp_color(c.card, c.primary, 0.12) } else { lerp_color(c.card, c.bg, 0.5) };
            ui.painter().rect_filled(row, CornerRadius::same(10), lerp_color(base, c.fg, hover * 0.05));
            if p.me {
                ui.painter().rect_stroke(row, CornerRadius::same(10), Stroke::new(1.0f32, lerp_color(c.border, c.primary, 0.6)), egui::StrokeKind::Inside);
            }
            let x = |share: f32| row.left() + 12.0 + share * (w - 24.0);
            let cy = row.center().y;
            if let Some(tex) = self.thumb(&format!("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/Icon_Character_{}.png", p.class)) {
                let [tw, th] = tex.size();
                let s = 32.0 / tw.max(th) as f32;
                egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, egui::Rect::from_center_size(egui::pos2(x(0.0) + 16.0, cy), vec2(tw as f32 * s, th as f32 * s)));
            }
            let name = ui.painter().text(egui::pos2(x(0.0) + 42.0, cy - 8.0), egui::Align2::LEFT_CENTER, shorten(&p.name, 22), egui::FontId::new(14.0, semibold()), c.fg);
            let mut tag_x = name.right() + 6.0;
            for (on, text, col) in [(mvp == Some(i), "👑 MVP", gold), (p.me, t("DU", "YOU"), c.primary)] {
                if on {
                    let g = ui.painter().layout_no_wrap(text.into(), egui::FontId::new(10.0, semibold()), col);
                    let r = egui::Rect::from_min_size(egui::pos2(tag_x, cy - 16.0), g.size() + vec2(10.0, 4.0));
                    ui.painter().rect_filled(r, CornerRadius::same(4), lerp_color(c.card, col, 0.22));
                    ui.painter().galley(r.min + vec2(5.0, 2.0), g, col);
                    tag_x = r.right() + 4.0;
                }
            }
            ui.painter().text(egui::pos2(x(0.0) + 42.0, cy + 9.0), egui::Align2::LEFT_CENTER, &p.class, egui::FontId::proportional(11.0), c.muted_fg);
            let num = |ui: &Ui, share: f32, text: String, col: Color32| {
                ui.painter().text(egui::pos2(x(share), cy - 4.0), egui::Align2::LEFT_CENTER, text, egui::FontId::new(15.0, semibold()), col);
            };
            let bar = |ui: &Ui, share: f32, len: f32, frac: f32, col: Color32| {
                let r = egui::Rect::from_min_size(egui::pos2(x(share), cy + 9.0), vec2(len * (w - 24.0) - 14.0, 5.0));
                ui.painter().rect_filled(r, CornerRadius::same(3), c.muted);
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * frac, r.height())), CornerRadius::same(3), col);
            };
            num(ui, 0.30, p.level.to_string(), c.fg);
            num(ui, 0.38, p.kills.to_string(), red);
            bar(ui, 0.38, 0.15, p.kills as f32 / max_k, red);
            num(ui, 0.53, short_num(p.damage as u64), gold);
            bar(ui, 0.53, 0.17, p.damage as f32 / max_d, gold);
            num(ui, 0.70, p.revived.to_string(), Color32::from_rgb(70, 200, 120));
            num(ui, 0.78, p.deaths.to_string(), if p.deaths > 0 { red } else { c.fg });
            num(ui, 0.85, format!("{:.0}", p.minerals), blue);
            num(ui, 0.93, format!("{:.0}", p.healed), Color32::from_rgb(70, 200, 120));
            if !p.cause.is_empty() {
                resp.on_hover_text(crate::tf!("Todesursache: {}", "Cause of death: {}", p.cause));
            }
            ui.add_space(4.0);
        }
    }

    /// Damage per type (with element colours and icons), the most hit enemies, and the rest.
    fn run_details(&mut self, ui: &mut Ui, run: &save::Run) {
        let c = pal();
        let bars = |me: &mut Self, ui: &mut Ui, title: &str, rows: &[(String, f64)], colour: &dyn Fn(&str) -> (Color32, String)| {
            ui.label(RichText::new(title).family(semibold()).color(c.fg));
            ui.add_space(4.0);
            let max = rows.first().map_or(1.0, |r| r.1.max(1.0));
            for (name, v) in rows.iter().take(6) {
                let (col, icon) = colour(name);
                ui.horizontal(|ui| {
                    let (slot, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    if let Some(tex) = (!icon.is_empty()).then(|| me.thumb(&icon)).flatten() {
                        egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, slot);
                    }
                    ui.add_sized(vec2(150.0, 18.0), egui::Label::new(RichText::new(shorten(name, 22)).color(c.fg)).truncate());
                    let (r, _) = ui.allocate_exact_size(vec2((ui.available_width() - 70.0).max(40.0), 10.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(5), c.muted);
                    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * (*v / max) as f32, r.height())), CornerRadius::same(5), col);
                    ui.label(RichText::new(short_num(*v as u64)).family(semibold()).color(col));
                });
            }
        };
        let element = |n: &str| match nexus::element(n) {
            Some((rgb, file)) => (Color32::from_rgb(rgb[0], rgb[1], rgb[2]), if file.is_empty() { String::new() } else { nexus::file_url(file) }),
            None => (c.primary, String::new()),
        };
        let enemy = |_: &str| (Color32::from_rgb(235, 90, 80), String::new());
        if run.by_type.is_empty() {
            // The game keeps the damage breakdown only for the player who hosted the run.
            ui.label(RichText::new(t("Schadensdetails speichert das Spiel nur, wenn du den Run gehostet hast.", "The game keeps the damage breakdown only for runs you hosted.")).small().color(c.muted_fg));
        } else {
            ui.columns(2, |cols| {
                bars(self, &mut cols[0], t("Schaden nach Art", "Damage by type"), &run.by_type, &element);
                bars(self, &mut cols[1], t("Am meisten getroffen", "Most damage to"), &run.enemies, &enemy);
            });
        }
        ui.add_space(10.0);
        self.run_team(ui, run);
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let mut facts = vec![
                (t("Cooper-Kills", "Cooper kills"), run.cooper_kills.to_string()),
                (t("Cooper-Schaden", "Cooper damage"), short_num(run.cooper_damage as u64)),
            ];
            if !run.cause.is_empty() {
                facts.push((t("Todesursache", "Cause of death"), run.cause.clone()));
            }
            for (k, v) in facts {
                let mut job = egui::text::LayoutJob::default();
                job.append(&format!("{k}\n"), 0.0, egui::TextFormat::simple(egui::FontId::proportional(11.0), c.muted_fg));
                job.append(&v, 0.0, egui::TextFormat::simple(egui::FontId::new(15.0, semibold()), c.fg));
                ui.add(egui::Button::new(job).fill(c.bg).stroke(Stroke::new(1.0f32, c.border)).corner_radius(CornerRadius::same(8)).sense(Sense::hover()));
            }
        });
    }

    /// The game's enhancement tree, redrawn with its icons: click any enhancement to own it.
    fn enhancement_card(&mut self, ui: &mut Ui, sum: &save::Summary) {
        let c = pal();
        let tree = enhancements::TREE;
        // The game's icons as the wiki keeps them (a few under another name; three aren't there).
        let icons: Vec<Option<egui::TextureHandle>> = enhancements::ICON_NAMES
            .iter()
            .map(|n| {
                let n = n.replace("AmmoPounch", "AmmoPouch").replace("SteadyAim", "TriggerDiscipline");
                self.thumb(&nexus::file_url(&format!("{n}.png")))
            })
            .collect();
        // Tier colours: the higher the tier (and its chip cost), the warmer.
        let tier = |n: u8| match n {
            1 => Color32::from_rgb(110, 190, 255),
            2 => Color32::from_rgb(90, 210, 140),
            3 => Color32::from_rgb(190, 130, 250),
            _ => Color32::from_rgb(245, 185, 70),
        };
        settings_card(ui, t("Verbesserungsbaum", "Enhancement tree"), |ui| {
            let all = self.save_enh;
            let chosen_n = if all { tree.len() } else { self.save_enh_nodes.len() };
            let cost: u32 = tree.iter().filter(|n| all || self.save_enh_nodes.contains(&n.0)).map(|n| n.5 as u32).sum();
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::tf!("{}/{} gewählt · {} Chips", "{}/{} chosen · {} chips", chosen_n, tree.len(), cost)).size(15.0).family(semibold()).color(c.primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if outline_button(ui, t("Wie im Spielstand", "As in the save")).clicked() {
                        self.save_enh = false;
                        self.save_enh_nodes = sum.enhancements.clone();
                    }
                    if outline_button(ui, t("Keine", "None")).clicked() {
                        self.save_enh = false;
                        self.save_enh_nodes.clear();
                    }
                    if outline_button(ui, t("Alle", "All")).clicked() {
                        self.save_enh = true;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Klicke Verbesserungen an, um sie zu besitzen – ohne Chips und ohne den Weg dorthin. Grüner Punkt = schon im Spielstand. Stufen:", "Click enhancements to own them – no chips, no need to buy the way there. Green dot = already in the save. Tiers:")).small().color(c.muted_fg));
                for k in 1..=4u8 {
                    ui.label(RichText::new(format!("● {k}")).small().color(tier(k)));
                }
            });
            ui.add_space(6.0);
            let (x0, x1) = tree.iter().fold((i32::MAX, i32::MIN), |(a, b), n| (a.min(n.1), b.max(n.1)));
            let (y0, y1) = tree.iter().fold((i32::MAX, i32::MIN), |(a, b), n| (a.min(n.2), b.max(n.2)));
            let w = ui.available_width();
            let scale = ((w - 120.0) / (x1 - x0) as f32).min(0.75);
            let (rect, _) = ui.allocate_exact_size(vec2(w, (y1 - y0) as f32 * scale + 90.0), Sense::hover());
            let left = rect.center().x - (x1 - x0) as f32 * scale / 2.0;
            let pos = |n: &enhancements::Node| egui::pos2(left + (n.1 - x0) as f32 * scale, rect.top() + 34.0 + (n.2 - y0) as f32 * scale);
            let p = ui.painter_at(rect);
            let on = |id: i32| all || self.save_enh_nodes.contains(&id);
            // Links, lit between two chosen enhancements.
            for n in tree {
                for l in n.3 {
                    if let Some(m) = tree.iter().find(|m| m.0 == *l) {
                        let lit = on(n.0) && on(m.0);
                        p.line_segment([pos(n), pos(m)], Stroke::new(if lit { 3.0f32 } else { 2.0 }, if lit { lerp_color(c.border, c.primary, 0.7) } else { c.border }));
                    }
                }
            }
            let side = (scale * 62.0).clamp(28.0, 46.0);
            let mut clicked = None;
            for n in tree {
                let ctr = pos(n);
                let r = egui::Rect::from_center_size(ctr, vec2(side, side));
                let resp = ui.interact(r, ui.id().with(("enh", n.0)), Sense::click());
                let col = tier(n.5);
                let lit = on(n.0);
                // A diamond frame like the game's nodes, filled in its tier colour when chosen.
                let d = side * 0.62;
                let diamond = vec![ctr + vec2(0.0, -d), ctr + vec2(d, 0.0), ctr + vec2(0.0, d), ctr + vec2(-d, 0.0)];
                p.add(egui::Shape::convex_polygon(diamond, if lit { lerp_color(c.card, col, 0.35) } else { c.bg }, Stroke::new(if resp.hovered() { 2.5f32 } else { 1.5 }, if lit || resp.hovered() { col } else { lerp_color(c.border, col, 0.35) })));
                match icons.get(n.7.max(0) as usize).cloned().flatten() {
                    Some(tex) => {
                        let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        p.image(tex.id(), egui::Rect::from_center_size(ctr, vec2(side * 0.62, side * 0.62)), full, if lit { Color32::WHITE } else { Color32::from_gray(90) });
                    }
                    None => {
                        let initials: String = n.4.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect();
                        p.text(ctr, egui::Align2::CENTER_CENTER, initials, egui::FontId::new(side * 0.3, semibold()), if lit { Color32::WHITE } else { c.muted_fg });
                    }
                }
                if sum.enhancements.contains(&n.0) {
                    p.circle(ctr + vec2(d * 0.75, -d * 0.75), 4.0, Color32::from_rgb(70, 190, 110), Stroke::new(1.0f32, c.bg));
                }
                // Short name and tier under the node.
                let name: String = n.4.chars().take(14).collect();
                p.text(ctr + vec2(0.0, d + 3.0), egui::Align2::CENTER_TOP, format!("{name} {}", ["", "I", "II", "III", "IV"][n.5.min(4) as usize]), egui::FontId::proportional(10.0), if lit { c.fg } else { c.muted_fg });
                let tip = format!("{} – {}\n{}\n{}", n.4, crate::tf!("Stufe {}", "Tier {}", n.5), if n.6.is_empty() { "–" } else { n.6 }, crate::tf!("Kostet im Spiel {} Chip(s)", "Costs {} chip(s) in the game", n.5));
                if resp.on_hover_text(tip).clicked() {
                    clicked = Some(n.0);
                }
            }
            if let Some(id) = clicked {
                if self.save_enh {
                    // Leaving "all": start from all of them, minus this one.
                    self.save_enh = false;
                    self.save_enh_nodes = tree.iter().map(|n| n.0).collect();
                }
                match self.save_enh_nodes.iter().position(|x| *x == id) {
                    Some(i) => {
                        self.save_enh_nodes.remove(i);
                    }
                    None => self.save_enh_nodes.push(id),
                }
            }
        });
    }

    /// The trophy wall: one trophy per boss and biome; claimed trophies unlock small stat bonuses.
    fn trophy_card(&mut self, ui: &mut Ui, sum: &save::Summary) {
        let c = pal();
        let gold = Color32::from_rgb(240, 190, 70);
        settings_card(ui, t("🏆 Trophäenwand", "🏆 Trophy wall"), |ui| {
            // Taken out while drawing (the pictures need `self`), put back at the end.
            let Some(mut chosen_v) = self.save_troph.take() else {
                ui.label(RichText::new(t("Noch keine Trophäenwand im Spielstand – besiege einmal einen Boss.", "No trophy wall in the save yet – beat a boss once.")).color(c.muted_fg));
                return;
            };
            let chosen = &mut chosen_v;
            let count = chosen.len();
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::tf!("{} von 40 Trophäen", "{} of 40 trophies", count)).size(15.0).family(semibold()).color(gold));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if outline_button(ui, t("Wie im Spielstand", "As in the save")).clicked() {
                        *chosen = sum.trophies.clone().unwrap_or_default();
                    }
                    if outline_button(ui, t("Keine", "None")).clicked() {
                        chosen.clear();
                    }
                    if outline_button(ui, t("Alle", "All")).clicked() {
                        *chosen = all_trophies();
                    }
                });
            });
            ui.label(RichText::new(t("Klicke die Boss-Trophäen an, um sie zu beanspruchen. Je mehr Trophäen, desto mehr Boni unten.", "Click the boss trophies to claim them. The more trophies, the more bonuses below.")).small().color(c.muted_fg));
            ui.add_space(8.0);
            // Bonus track: 0 to 40 trophies with a mark at each bonus.
            let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
            let bar = egui::Rect::from_min_max(egui::pos2(track.left() + 10.0, track.top() + 8.0), egui::pos2(track.right() - 10.0, track.top() + 16.0));
            let p = ui.painter();
            p.rect_filled(bar, CornerRadius::same(4), c.muted);
            p.rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * (count as f32 / 40.0).min(1.0), bar.height())), CornerRadius::same(4), gold);
            let mut tips = Vec::new();
            for (need, de, en) in save::TROPHY_BONUSES {
                let x = bar.left() + bar.width() * need as f32 / 40.0;
                let got = count >= need;
                let col = if got { Color32::from_rgb(70, 200, 120) } else { c.muted_fg };
                p.circle(egui::pos2(x, bar.center().y), 6.0, if got { col } else { c.card }, Stroke::new(1.5f32, col));
                p.text(egui::pos2(x, bar.bottom() + 6.0), egui::Align2::CENTER_TOP, need.to_string(), egui::FontId::new(10.0, semibold()), col);
                p.text(egui::pos2(x, bar.bottom() + 20.0), egui::Align2::CENTER_TOP, if is_english() { en } else { de }, egui::FontId::proportional(9.0), col);
                tips.push((egui::Rect::from_center_size(egui::pos2(x, bar.center().y + 16.0), vec2(30.0, 50.0)), need, if is_english() { en } else { de }, got));
            }
            for (r, need, name, got) in tips {
                ui.interact(r, ui.id().with(("bonus", need)), Sense::hover()).on_hover_text(format!("{name}: {}", if got { t("freigeschaltet", "unlocked").to_string() } else { crate::tf!("ab {} Trophäen", "from {} trophies", need) }));
            }
            ui.add_space(8.0);
            // One card per biome, like the game's wall: its picture, and the four bosses' trophies.
            let biome_art: [(&str, &str); 10] = [
                ("Icon_Biome_LushDownpoyr.png", "Dense_biozone_preview.png"),
                ("Icon_Biome_RadioactiveZone.png", "Radioactive_exclusion_zone_preview.png"),
                ("Icon_Biome_Sandblast.png", "Sandblasted_corridors_preview.png"),
                ("Icon_Biome_Azura.png", "Azure_weald_preview.png"),
                ("Icon_Biome_MagmaCave.png", "Magma_core_preview.png"),
                ("Icon_Biome_FungusBog.png", "Fungus_bogs_preview.png"),
                ("Icon_Biome_Salt.png", "Salt_pits_preview.png"),
                ("Icon_Biome_IceCave.png", "Glacial_strata_preview.png"),
                ("Icon_Biome_HollowBough.png", "Hollow_bough_preview.png"),
                ("Icon_Biome_CrystalCave.png", "Crystalline_caverns_preview.png"),
            ];
            let boss_art = ["Icon_Boss_Gotoorak.png", "Icon_Boss_Bastion.png", "Icon_Boss_Rammer.png", "Icon_Boss_Bullethell.png"];
            let cw = (ui.available_width() - 16.0) / 2.0;
            let mut toggle = None;
            grid(ui, save::BIOMES.len(), cw, 150.0, |ui, b| {
                let r = ui.max_rect();
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(12), c.bg);
                if let Some(tex) = self.thumb(&nexus::file_url(biome_art[b].1)) {
                    // Cover the card, cropping the picture's middle; darkened so the trophies stand out.
                    let [tw, th] = tex.size();
                    let (ar, ir) = (r.width() / r.height(), tw as f32 / th as f32);
                    let uv = if ir > ar { let w = ar / ir; egui::Rect::from_min_max(egui::pos2(0.5 - w / 2.0, 0.0), egui::pos2(0.5 + w / 2.0, 1.0)) } else { let h = ir / ar; egui::Rect::from_min_max(egui::pos2(0.0, 0.5 - h / 2.0), egui::pos2(1.0, 0.5 + h / 2.0)) };
                    egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).uv(uv).tint(Color32::from_gray(95)).corner_radius(CornerRadius::same(12)).paint_at(ui, r);
                }
                let done = save::BOSSES.iter().all(|(id, _)| chosen.contains(&(b as i64, id.to_string())));
                p.rect_stroke(r, CornerRadius::same(12), Stroke::new(if done { 2.0f32 } else { 1.0 }, if done { gold } else { c.border }), egui::StrokeKind::Inside);
                if let Some(tex) = self.thumb(&nexus::file_url(biome_art[b].0)) {
                    egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).paint_at(ui, egui::Rect::from_min_size(r.min + vec2(12.0, 10.0), vec2(28.0, 28.0)));
                }
                p.text(r.min + vec2(48.0, 24.0), egui::Align2::LEFT_CENTER, save::BIOMES[b], egui::FontId::new(15.0, semibold()), Color32::WHITE);
                if done {
                    p.text(r.right_top() + vec2(-12.0, 24.0), egui::Align2::RIGHT_CENTER, t("✔ Komplett", "✔ Complete"), egui::FontId::new(11.0, semibold()), gold);
                }
                let slot = ((r.width() - 24.0 - 3.0 * 10.0) / 4.0).min(80.0);
                for (k, (id, boss)) in save::BOSSES.iter().enumerate() {
                    let s = egui::Rect::from_min_size(egui::pos2(r.left() + 12.0 + k as f32 * (slot + 10.0), r.bottom() - 12.0 - 84.0), vec2(slot, 84.0));
                    let key = (b as i64, id.to_string());
                    let on = chosen.contains(&key);
                    let resp = ui.interact(s, ui.id().with(("trophy", b, k)), Sense::click());
                    let hover = resp.hovered();
                    p.rect(s, CornerRadius::same(10), if on { Color32::from_rgba_unmultiplied(60, 45, 10, 200) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 150) }, Stroke::new(if on || hover { 1.5f32 } else { 1.0 }, if on { gold } else if hover { c.fg } else { c.border }), egui::StrokeKind::Inside);
                    if let Some(tex) = self.thumb(&nexus::file_url(boss_art[k])) {
                        let [tw, th] = tex.size();
                        let sc = (slot - 16.0).min(52.0) / tw.max(th) as f32;
                        egui::Image::new(egui::load::SizedTexture::from_handle(&tex)).tint(if on { Color32::WHITE } else { Color32::from_gray(55) }).paint_at(ui, egui::Rect::from_center_size(s.center() - vec2(0.0, 10.0), vec2(tw as f32 * sc, th as f32 * sc)));
                    }
                    p.text(egui::pos2(s.center().x, s.bottom() - 8.0), egui::Align2::CENTER_BOTTOM, *boss, egui::FontId::proportional(10.0), if on { gold } else { c.muted_fg });
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{boss} – {}", save::BIOMES[b])).clicked() {
                        toggle = Some(key);
                    }
                }
            });
            if let Some(key) = toggle {
                match chosen.iter().position(|x| *x == key) {
                    Some(i) => {
                        chosen.remove(i);
                    }
                    None => chosen.push(key),
                }
            }
            self.save_troph = Some(chosen_v);
        });
    }

    /// The game's two cosmetic trees, redrawn: click any item to own it (no need to buy the way there).
    fn cosmetics_card(&mut self, ui: &mut Ui, sum: &save::Summary) {
        use cosmetics::Kind;
        // Each node's picture, cut from in-game screenshots of the sheets (see target/sav/atlas.ps1).
        let atlas = self.cos_tex[self.save_sheet]
            .get_or_insert_with(|| {
                let bytes: &[u8] = if self.save_sheet == 0 { include_bytes!("../assets/cosmetics1.png") } else { include_bytes!("../assets/cosmetics2.png") };
                let img = image::load_from_memory(bytes).expect("cosmetics atlas").to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
                ui.ctx().load_texture(format!("cosmetics{}", self.save_sheet), ci, egui::TextureOptions::LINEAR)
            })
            .clone();
        settings_card(ui, t("Kosmetik einzeln freischalten", "Unlock single cosmetics"), |ui| {
            let Some(chosen) = self.save_cos.as_mut() else {
                ui.label(RichText::new(t("Noch keine Kosmetik-Daten im Spielstand – kaufe einmal etwas im Kosmetik-Menü des Spiels.", "No cosmetics data in the save yet – buy something in the game's cosmetics menu once.")).color(pal().muted_fg));
                return;
            };
            ui.horizontal(|ui| {
                for s in 0..2 {
                    let label = crate::tf!("Baum {} ({}/{})", "Tree {} ({}/{})", s + 1, chosen[s].len(), save::SHEETS[s].1.len());
                    if tab_button(ui, &label, self.save_sheet == s).clicked() {
                        self.save_sheet = s;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let s = self.save_sheet;
                    if outline_button(ui, t("Wie im Spielstand", "As in the save")).clicked() {
                        chosen[s] = sum.cosmetics.as_ref().map(|c| c[s].clone()).unwrap_or_default();
                    }
                    if outline_button(ui, t("Keine", "None")).clicked() {
                        chosen[s].clear();
                    }
                    if outline_button(ui, t("Alle", "All")).clicked() {
                        chosen[s] = save::sheet_ids(s);
                    }
                });
            });
            ui.label(RichText::new(t("Klicke Items an, um sie zu besitzen – ohne den Weg dorthin freizuschalten. Hell = ausgewählt, grüner Punkt = schon im Spielstand.", "Click items to own them – without unlocking the way there. Bright = chosen, green dot = already in the save.")).small().color(pal().muted_fg));
            ui.add_space(6.0);
            let sheet = save::SHEETS[self.save_sheet].1;
            let had = sum.cosmetics.as_ref().map(|c| c[self.save_sheet].clone()).unwrap_or_default();
            let chosen = &mut chosen[self.save_sheet];
            let (x0, x1) = sheet.iter().fold((i32::MAX, i32::MIN), |(a, b), n| (a.min(n.1), b.max(n.1)));
            let (y0, y1) = sheet.iter().fold((i32::MAX, i32::MIN), |(a, b), n| (a.min(n.2), b.max(n.2)));
            let w = ui.available_width();
            let scale = ((w - 60.0) / (x1 - x0) as f32).min(0.9);
            let h = (y1 - y0) as f32 * scale + 60.0;
            let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let left = rect.center().x - (x1 - x0) as f32 * scale / 2.0;
            let pos = |n: &cosmetics::Node| egui::pos2(left + (n.1 - x0) as f32 * scale, rect.top() + 30.0 + (n.2 - y0) as f32 * scale);
            let p = ui.painter_at(rect);
            for n in sheet {
                for l in n.3.iter().filter(|l| **l > n.0) {
                    if let Some(m) = sheet.iter().find(|m| m.0 == *l) {
                        p.line_segment([pos(n), pos(m)], Stroke::new(2.0f32, pal().border));
                    }
                }
            }
            let green = Color32::from_rgb(70, 190, 110);
            for (j, n) in sheet.iter().enumerate() {
                let c = pos(n);
                // Items are boxes like in the game, merit nodes smaller.
                let side = scale * if n.4 == Kind::Resource { 46.0 } else { 64.0 };
                let r = egui::Rect::from_center_size(c, vec2(side, side));
                let resp = ui.interact(r, ui.id().with(("cos", self.save_sheet, n.0)), Sense::click());
                let on = chosen.contains(&n.0);
                let uv = egui::Rect::from_min_size(egui::pos2((j % 10) as f32 / 10.0, (j / 10) as f32 / 9.0), vec2(0.1, 1.0 / 9.0));
                p.rect_filled(r, CornerRadius::same(4), pal().bg);
                p.image(atlas.id(), r, uv, if on { Color32::WHITE } else { Color32::from_gray(70) });
                let stroke = if resp.hovered() { Stroke::new(2.0f32, pal().fg) } else if on { Stroke::new(2.0f32, pal().primary) } else { Stroke::new(1.0f32, pal().border) };
                p.rect_stroke(r, CornerRadius::same(4), stroke, egui::StrokeKind::Outside);
                if had.contains(&n.0) {
                    p.circle(r.right_top(), 4.0, green, Stroke::new(1.0f32, pal().bg));
                }
                let kind = match n.4 {
                    Kind::Vanity => t("Aussehen", "Vanity"),
                    Kind::Pickaxe => t("Spitzhacke", "Pickaxe"),
                    Kind::Pose => t("Siegerpose", "Victory pose"),
                    Kind::Resource => t("Ressource", "Resource"),
                };
                let class = n.6.strip_suffix("ID").map(|c| format!(" · {c}")).unwrap_or_default();
                let resp = resp.on_hover_text(format!("{}\n{kind}{class}", cosmetics::label(n.5)));
                if resp.clicked() {
                    match chosen.iter().position(|x| *x == n.0) {
                        Some(i) => {
                            chosen.remove(i);
                        }
                        None => chosen.push(n.0),
                    }
                }
            }
        });
    }

    fn delete_dialog(&mut self, ctx: &egui::Context) {
        let Some(key) = self.confirm_delete.clone() else { return };
        let name = self.lib.mods.iter().find(|m| m.key == key).map(|m| m.name.clone()).unwrap_or_default();
        egui::Window::new(t("Mod entfernen?", "Remove mod?"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(egui::Frame::new().fill(pal().card).stroke(Stroke::new(1.0f32, pal().border)).corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                ui.label(RichText::new(crate::tf!("\"{}\" wird aus dem Spielordner gelöscht.", "\"{}\" will be deleted from the game folder.", name)).color(pal().fg));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if danger_button(ui, t("Entfernen", "Remove")).clicked() {
                        match self.lib.remove(&key) {
                            Ok(()) => self.toast(crate::tf!("{} entfernt", "{} removed", name), false),
                            Err(e) => self.toast(e, true),
                        }
                        self.confirm_delete = None;
                    }
                    if outline_button(ui, t("Abbrechen", "Cancel")).clicked() {
                        self.confirm_delete = None;
                    }
                });
            });
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| now - t.1 < 6.0);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new("toasts".into()).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -36.0)).show(ctx, |ui| {
            for (t, born, err) in &self.toasts {
                let age = (now - born) as f32;
                // Fade in over 0.15 s, out over the last 0.5 s.
                let a = (age / 0.15).min(1.0).min((6.0 - age) / 0.5).clamp(0.0, 1.0);
                ui.scope(|ui| {
                    ui.set_opacity(a);
                    egui::Frame::new()
                        .fill(pal().toast)
                        .stroke(Stroke::new(1.0f32, if *err { pal().destructive } else { pal().border }))
                        .shadow(egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(90) })
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(360.0);
                            ui.label(RichText::new(t).color(pal().fg));
                        });
                });
                ui.add_space(8.0);
            }
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }

    // ---------- checks ----------

    fn run_self_test(&mut self, ctx: &egui::Context) {
        let pages = [Page::Library, Page::Store, Page::Settings, Page::Downloads, Page::AddMods];
        let f = self.frame as usize;
        if (5..5 + pages.len() * 5).contains(&f) && f % 5 == 0 {
            self.page = pages[(f - 5) / 5];
        }
        if f == 31 {
            let seen = pages.iter().filter(|p| self.visited.contains(p)).count();
            self.test_steps.push(serde_json::json!({"step": "move", "passed": seen == pages.len(), "detail": format!("visited {seen} of {} pages through the sidebar", pages.len())}));
            self.page = Page::Library;
        }
        if f == 32 {
            let r = self.self_test_install();
            self.test_steps.push(match r {
                Ok(d) => serde_json::json!({"step": "act", "passed": true, "detail": d}),
                Err(e) => serde_json::json!({"step": "act", "passed": false, "detail": e}),
            });
        }
        if f == 40 {
            let h = &self.hud;
            let ok = h.sidebar && h.topbar && h.statusbar && h.page_header && self.lib.mods.len() == 1;
            self.test_steps.push(serde_json::json!({"step": "hud", "passed": ok, "detail": format!("sidebar={} launch bar={} status bar={} page header={}, library shows {} mod(s)", h.sidebar, h.topbar, h.statusbar, h.page_header, self.lib.mods.len())}));
            let out = serde_json::json!({"version": 1, "steps": self.test_steps});
            if let Some(p) = &self.out_file {
                let _ = std::fs::write(p, serde_json::to_string_pretty(&out).unwrap());
            }
            let _ = std::fs::remove_dir_all(&self.lib.data_dir);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Installs a generated .zip into a throw-away game folder and flips it off and on.
    fn self_test_install(&mut self) -> Result<String, String> {
        let zip_path = self.lib.data_dir.join("TestMod.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).map_err(|e| e.to_string())?);
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("TestMod/TestMod_P.pak", o).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut z, b"pak").map_err(|e| e.to_string())?;
            z.start_file("TestMod/readme.txt", o).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut z, b"hi").map_err(|e| e.to_string())?;
            z.finish().map_err(|e| e.to_string())?;
        }
        let paks = self.lib.paks_dir().ok_or("no Paks folder")?;
        let key = self.lib.install(&zip_path, InstalledMod { name: "Test Mod".into(), ..Default::default() })?;
        let installed = paks.join("TestMod_P.pak").exists() && !paks.join("readme.txt").exists();
        self.lib.set_enabled(&key, false)?;
        let off = paks.join("TestMod_P.pak.disabled").exists() && !paks.join("TestMod_P.pak").exists();
        self.lib.set_enabled(&key, true)?;
        let on = paks.join("TestMod_P.pak").exists();
        if installed && off && on {
            Ok("installed a .zip into Paks, switched it off (.disabled) and on again".into())
        } else {
            Err(format!("installed={installed} off={off} on={on}"))
        }
    }
}

/// Cuts away fully transparent borders (wiki icons sit small in a big empty canvas).
fn trim_transparent(img: image::RgbaImage) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 8 {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    if x1 < x0 || (x0 == 0 && y0 == 0 && x1 == w - 1 && y1 == h - 1) {
        return img;
    }
    image::imageops::crop_imm(&img, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image()
}

fn toggle_maximized(ctx: &egui::Context) {
    let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
}

/// Without Windows' frame the window has no resize borders; these 5 px edges stand in for them.
fn resize_edges(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.screen_rect();
    let m = 5.0;
    let (l, rt, tp, b) = (pos.x < r.left() + m, pos.x > r.right() - m, pos.y < r.top() + m, pos.y > r.bottom() - m);
    let dir = match (l, rt, tp, b) {
        (true, _, true, _) => D::NorthWest,
        (_, true, true, _) => D::NorthEast,
        (true, _, _, true) => D::SouthWest,
        (_, true, _, true) => D::SouthEast,
        (true, ..) => D::West,
        (_, true, ..) => D::East,
        (_, _, true, _) => D::North,
        (_, _, _, true) => D::South,
        _ => return,
    };
    ctx.set_cursor_icon(match dir {
        D::North | D::South => egui::CursorIcon::ResizeVertical,
        D::East | D::West => egui::CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
    });
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

impl App {
    /// Saves the window state shortly after it changes, and right away when the window closes.
    fn track_window(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Normal {
            return;
        }
        let now = ctx.input(|i| i.time);
        let cur = winstate::current(ctx, self.win);
        if cur != self.win {
            self.win = cur;
            self.win_changed_at = now;
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        if let Some(w) = self.win {
            if Some(w) != self.win_saved {
                if closing || now - self.win_changed_at > 0.5 {
                    winstate::save(&self.lib.data_dir, &w);
                    self.win_saved = Some(w);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(600));
                }
            }
        }
    }
}

impl eframe::App for App {
    // eframe's default is near-black, which shows as dark seams between panels in the light theme.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        pal().bg.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.frame += 1;
        self.webview_rect = None;
        self.poll();
        self.track_window(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.install_local(dropped);
        }
        let (back, fwd) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
                i.pointer.button_pressed(egui::PointerButton::Extra2) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)),
            )
        });
        if back {
            self.go_back();
        }
        if fwd {
            self.go_forward();
        }
        // Status bar across the bottom, sidebar full height on the left, top bar over the page.
        self.status_bar(ctx);
        self.sidebar(ctx);
        self.top_bar(ctx);
        // Each page fades and slides in briefly when it opens.
        let now = ctx.input(|i| i.time);
        if self.page != self.shown_page {
            self.wiki_focus = self.page == Page::Wiki;
            self.shown_page = self.page;
            self.page_since = now;
        }
        let k = ((now - self.page_since) / 0.22).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - k).powi(3);
        if k < 1.0 {
            ctx.request_repaint();
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal().bg).inner_margin(Margin::symmetric(24, 20))).show(ctx, |ui| {
            ui.set_opacity(ease);
            ui.add_space((1.0 - ease) * 10.0);
            self.visited.insert(self.page);
            match self.page {
                Page::Library => self.page_library(ui),
                Page::Store => self.page_store(ui),
                Page::Detail(id) => self.page_detail(ui, id),
                Page::Downloads => self.page_downloads(ui),
                Page::AddMods => self.page_add(ui),
                Page::Settings => self.page_settings(ui),
                Page::Wiki => self.page_wiki(ui),
                Page::SaveEditor => self.page_save(ui),
                Page::Runs => self.page_runs(ui),
                Page::WikiView => self.page_wiki_view(ui),
                Page::WikiArticle => self.page_wiki_article(ui),
            }
        });
        self.place_webview(ctx, frame);
        if self.page != self.last_page {
            self.back_stack.push(self.last_page);
            if self.back_stack.len() > 50 {
                self.back_stack.remove(0);
            }
            self.fwd_stack.clear();
            self.last_page = self.page;
        }
        if self.mode == Mode::Normal {
            resize_edges(ctx);
        }
        self.delete_dialog(ctx);
        self.remove_all_dialog(ctx);
        self.profile_dialogs(ctx);
        self.draw_toasts(ctx);
        if self.downloads.iter().any(|d| matches!(d.state, DlState::Running)) || self.thumbs.values().any(|t| matches!(t, Thumb::Loading)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        match self.mode {
            Mode::Normal => {}
            Mode::SelfTest => {
                ctx.request_repaint();
                self.run_self_test(ctx);
            }
            Mode::Screenshot => {
                ctx.request_repaint();
                // Take it after 120 frames, or later while a page is still loading its list (at most ~10 s).
                let loading = (self.page == Page::Wiki && matches!(self.wiki_results, Some(None)))
                    || (self.page == Page::WikiArticle && matches!(self.wiki_articles.get(&self.wiki_title), Some(None))) || self.thumbs.values().any(|t| matches!(t, Thumb::Loading));
                let since = *self.shot_after.get_or_insert(ctx.input(|i| i.time));
                if self.frame >= 120 && !self.shot_taken && (!loading || ctx.input(|i| i.time) - since > 10.0) {
                    self.shot_taken = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                }
                let shot = ctx.input(|i| {
                    i.raw.events.iter().find_map(|e| match e {
                        egui::Event::Screenshot { image, .. } => Some(image.clone()),
                        _ => None,
                    })
                });
                if let (Some(img), Some(p)) = (shot, &self.out_file) {
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
                    if let Some(dir) = p.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = image::save_buffer(p, &bytes, img.size[0] as u32, img.size[1] as u32, image::ColorType::Rgba8);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ctx.input(|i| i.time) - since > 20.0 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}
