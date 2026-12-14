//! Mega Follow — satu app simple.
//! 1) Tempel link live / username host sekali, klik Mulai.
//! 2) Komen fb/999/done/follback masuk antrean sendiri (read-only, tanpa login).
//! 3) Satu kartu target besar; Buka & Follow membuka profil di webview
//!    tertanam, user tap Follow MANUAL. Tidak ada klik otomatis,
//!    tidak ada injeksi script ke TikTok, tidak ada cookie harvesting.
//! 4) Metode batch tile: 4 profil TikTok tampil sekaligus satu layar
//!    (grid 2x2) + 2 preload tersembunyi, WebContext/cache/login
//!    bersama. User tap Follow asli di tiap tile, lalu ✓ per tile
//!    atau Space = batch beres; lane langsung refill dari preload,
//!    tidak menunggu loading profil satu-satu.

use piratetok_live_rs::structs::TikTokLiveEvent;
use piratetok_live_rs::TikTokLive;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{PageLoadEvent, WebContext, WebView, WebViewBuilder};

const KEYWORDS: &[&str] = &["fb", "999", "9999", "done", "follback", "followback", "amanah"];
const TEMPLATES: &[&str] = &[
    "done kak, follback yaa", "sudah follow kak, ditunggu follbacknya",
    "done! saling support yuk kak", "udah ku follow, gantian ya kak",
    "done kak, semoga tembus 600 bareng", "sudah follow, follbacknya ditunggu kak",
    "done yaa, support balik kak", "ku follow duluan kak, follback yuk",
    "done, jangan lupa follback kak", "sudah ya kak, saling bantu naik",
];

#[derive(Clone, Serialize, Deserialize)]
struct Target {
    handle: String,
    nickname: String,
    avatar: String,
    comment: String,
    status: String, // antri|follow|followback|skip
    followed_on: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    name: String,
    limit: u32,
    pace: u32,
    targets: Vec<Target>,
}

fn default_lanes() -> usize { 4 }

#[derive(Clone, Serialize, Deserialize)]
struct Data {
    active: usize,
    tpl: usize,
    #[serde(default = "default_lanes")]
    lanes: usize,
    accounts: Vec<Account>,
}

impl Default for Data {
    fn default() -> Self {
        let mk = |name: &str| Account { name: name.into(), limit: 30, pace: 20, targets: Vec::new() };
        Data { active: 0, tpl: 0, lanes: 4, accounts: vec![mk("Tyan @tyan0432"), mk("SemenitTau"), mk("lilache07")] }
    }
}

struct App {
    data: Data,
    status: String,
    host: String,
    comments: u64,
    error: String,
    generation: u64,
    /// Handle (lowercase) yang profilnya selesai dimuat di slot preload.
    ready: HashSet<String>,
    /// Handle aksi terakhir (satu tile / satu batch) buat Urungkan.
    last_action: Vec<String>,
}

impl App {
    fn acc(&mut self) -> &mut Account {
        let i = self.data.active.min(self.data.accounts.len() - 1);
        &mut self.data.accounts[i]
    }
    fn add_comment(&mut self, handle: &str, nickname: &str, avatar: &str, text: &str) -> bool {
        self.comments += 1;
        if handle.is_empty() || !match_keywords(text) {
            return false;
        }
        let acc = self.acc();
        if acc.targets.iter().any(|t| t.handle.eq_ignore_ascii_case(handle)) {
            return false;
        }
        acc.targets.push(Target {
            handle: handle.into(),
            nickname: nickname.into(),
            avatar: avatar.into(),
            comment: text.into(),
            status: "antri".into(),
            followed_on: String::new(),
        });
        println!("[target] @{handle} masuk antrean (komen: {text})");
        true
    }
    fn mark(&mut self, handle: &str, done: bool) -> bool {
        let today = today_string();
        if let Some(t) = self.acc().targets.iter_mut()
            .find(|t| t.status == "antri" && t.handle.eq_ignore_ascii_case(handle)) {
            t.status = if done { "follow".into() } else { "skip".into() };
            t.followed_on = if done { today } else { String::new() };
            self.last_action = vec![t.handle.clone()];
            true
        } else { false }
    }
    /// Tandai satu batch (tile yang sedang tampil) sekaligus.
    fn batch_mark(&mut self, done: bool) -> Vec<String> {
        let lanes = self.data.lanes.clamp(1, 6);
        let handles: Vec<String> = self.queue_handles().into_iter().take(lanes).collect();
        let today = today_string();
        for t in self.acc().targets.iter_mut() {
            if t.status == "antri" && handles.iter().any(|h| h.eq_ignore_ascii_case(&t.handle)) {
                t.status = if done { "follow".into() } else { "skip".into() };
                t.followed_on = if done { today.clone() } else { String::new() };
            }
        }
        self.last_action = handles.clone();
        handles
    }
    fn undo_last(&mut self) -> bool {
        if self.last_action.is_empty() { return false; }
        let handles = std::mem::take(&mut self.last_action);
        for t in self.acc().targets.iter_mut() {
            if handles.iter().any(|h| h.eq_ignore_ascii_case(&t.handle)) {
                t.status = "antri".into();
                t.followed_on.clear();
            }
        }
        true
    }
    fn queue_handles(&self) -> Vec<String> {
        let acc = &self.data.accounts[self.data.active.min(self.data.accounts.len() - 1)];
        acc.targets.iter().filter(|t| t.status == "antri").map(|t| t.handle.clone()).collect()
    }
    fn view(&self) -> serde_json::Value {
        let acc = &self.data.accounts[self.data.active.min(self.data.accounts.len() - 1)];
        let today = today_string();
        let mut antri = acc.targets.iter().filter(|t| t.status == "antri");
        let next = antri.next();
        let upcoming = antri.next();
        serde_json::json!({
            "accounts": self.data.accounts.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
            "active": self.data.active,
            "status": self.status, "host": self.host, "comments": self.comments, "error": self.error,
            "today": acc.targets.iter().filter(|t| t.followed_on == today).count(),
            "limit": acc.limit, "pace": acc.pace,
            "queue": acc.targets.iter().filter(|t| t.status == "antri").count(),
            "followed": acc.targets.iter().filter(|t| !t.followed_on.is_empty()).count(),
            "followback": acc.targets.iter().filter(|t| t.status == "followback").count(),
            "template": TEMPLATES[self.data.tpl % TEMPLATES.len()],
            "next": next.map(|t| serde_json::json!({
                "handle": t.handle, "nickname": t.nickname, "avatar": t.avatar, "comment": t.comment,
                "ready": self.ready.contains(&t.handle.to_lowercase()) })),
            "upcoming": upcoming.map(|t| serde_json::json!({
                "handle": t.handle, "avatar": t.avatar,
                "ready": self.ready.contains(&t.handle.to_lowercase()) })),
            "lanes": self.data.lanes.clamp(1, 6),
            "canUndo": !self.last_action.is_empty(),
            "queueList": acc.targets.iter().filter(|t| t.status == "antri").take(14).map(|t| serde_json::json!({
                "handle": t.handle, "nickname": t.nickname, "avatar": t.avatar, "comment": t.comment,
                "ready": self.ready.contains(&t.handle.to_lowercase()) })).collect::<Vec<_>>(),
            "rows": acc.targets.iter().rev().take(200).map(|t| serde_json::json!({
                "handle": t.handle, "status": t.status, "comment": t.comment })).collect::<Vec<_>>(),
        })
    }
}

/// Rencana isi slot profil: slot yang sudah berisi handle yang masih
/// dibutuhkan TIDAK dimuat ulang (cache hit); handle yang kurang
/// dimuat ke slot bebas; slot sisa menyimpan profil lama sebagai cache.
fn plan_slots(current: &[Option<String>], queue: &[String], limit: usize) -> Vec<Option<String>> {
    let desired: Vec<&String> = queue.iter().take(limit.min(current.len())).collect();
    let mut plan: Vec<Option<String>> = vec![None; current.len()];
    for (i, cur) in current.iter().enumerate() {
        if let Some(h) = cur {
            if desired.iter().any(|d| d.eq_ignore_ascii_case(h)) && !plan.iter().flatten().any(|p| p.eq_ignore_ascii_case(h)) {
                plan[i] = Some(h.clone());
            }
        }
    }
    let mut missing: Vec<&String> = desired.into_iter()
        .filter(|d| !plan.iter().flatten().any(|p| p.eq_ignore_ascii_case(d)))
        .collect();
    for i in 0..plan.len() {
        if plan[i].is_none() {
            plan[i] = if !missing.is_empty() { Some(missing.remove(0).clone()) } else { current[i].clone() };
        }
    }
    plan
}

fn match_keywords(text: &str) -> bool {
    let lower = text.to_lowercase();
    let tokens: HashSet<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    KEYWORDS.iter().any(|k| {
        if k.chars().all(|c| c.is_ascii_digit()) {
            lower.contains(k)
        } else {
            tokens.contains(k) || lower.contains(k)
        }
    })
}

fn today_string() -> String {
    let days = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        / 86400) as i64;
    // Algoritma civil-from-days (Howard Hinnant), UTC.
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn data_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("mega-follow-data.json")))
        .unwrap_or_else(|| PathBuf::from("mega-follow-data.json"))
}

fn load_data() -> Data {
    let mut data: Data = std::fs::read_to_string(data_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if data.lanes != 2 && data.lanes != 4 {
        data.lanes = 4;
    }
    data
}

fn save_data(data: &Data) {
    if let Ok(s) = serde_json::to_string_pretty(data) {
        let _ = std::fs::write(data_path(), s);
    }
}

/// Ambil username host dari link live atau teks biasa.
fn parse_host(input: &str) -> String {
    let s = input.trim();
    if let Some(pos) = s.find("tiktok.com/@") {
        let rest = &s[pos + "tiktok.com/@".len()..];
        return rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_').collect();
    }
    s.trim_start_matches('@')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect()
}

type Shared = Arc<Mutex<App>>;
enum UserEvent {
    Refresh,
    Ipc(String),
    ProfileLoaded(usize, String),
}

/// Satu slot profil: child webview yang hidup terus (cache/login awet).
struct Slot {
    view: WebView,
    handle: Option<String>,
    shown: Option<(i64, i64, i64, i64)>,
}

/// Pool tile: `lanes` slot tampil di grid, 2 slot preload tersembunyi.
/// Lane yang selesai langsung diisi slot preload (swap bounds, tanpa
/// reload); slot yang bebas memuat target berikutnya di background.
struct Pool {
    slots: Vec<Slot>,
    lanes: usize,
    rects: Vec<(f64, f64, f64, f64)>,
}

impl Pool {
    fn reconcile(&mut self, queue: &[String], state: &Shared) {
        if self.slots.is_empty() {
            return;
        }
        let current: Vec<Option<String>> = self.slots.iter().map(|s| s.handle.clone()).collect();
        let plan = plan_slots(&current, queue, self.lanes + 2);
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if plan[i] != slot.handle {
                if let Some(handle) = &plan[i] {
                    state.lock().unwrap().ready.remove(&handle.to_lowercase());
                    println!("[tile] slot {i} memuat @{handle} di background");
                    let _ = slot.view.load_url(&format!("https://www.tiktok.com/@{handle}"));
                }
                slot.handle = plan[i].clone();
            }
        }
        // Lane i menampilkan queue[i]; slot preload disembunyikan.
        for slot in &mut self.slots {
            let lane = slot.handle.as_ref().and_then(|h| {
                queue.iter().take(self.lanes).position(|q| q.eq_ignore_ascii_case(h))
            });
            let target = lane.and_then(|i| self.rects.get(i).copied())
                .filter(|(_, _, w, h)| *w > 50.0 && *h > 50.0)
                .map(|(x, y, w, h)| (x.round() as i64, y.round() as i64, w.round() as i64, h.round() as i64));
            if target != slot.shown {
                match target {
                    Some((x, y, w, h)) => {
                        let _ = slot.view.set_bounds(wry::Rect {
                            position: wry::dpi::LogicalPosition::new(x as f64, y as f64).into(),
                            size: wry::dpi::LogicalSize::new(w as f64, h as f64).into(),
                        });
                        let _ = slot.view.set_visible(true);
                    }
                    None => {
                        let _ = slot.view.set_visible(false);
                    }
                }
                slot.shown = target;
            }
        }
    }
    fn reload(&mut self, state: &Shared, only: Option<&str>) {
        for slot in &self.slots {
            if let Some(handle) = &slot.handle {
                if only.map(|h| h.eq_ignore_ascii_case(handle)).unwrap_or(true) {
                    state.lock().unwrap().ready.remove(&handle.to_lowercase());
                    let _ = slot.view.load_url(&format!("https://www.tiktok.com/@{handle}"));
                }
            }
        }
    }
}

fn render(main_view: &WebView, state: &Shared) {
    let view = state.lock().unwrap().view();
    let _ = main_view.evaluate_script(&format!("window.render({view})"));
}

async fn run_reader(state: Shared, proxy: tao::event_loop::EventLoopProxy<UserEvent>, host: String, generation: u64) {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match TikTokLive::builder(&host).connect().await {
            Ok(mut stream) => {
                {
                    let mut s = state.lock().unwrap();
                    if s.generation != generation {
                        return;
                    }
                    s.status = "live".into();
                    s.error.clear();
                }
                println!("[live] Terhubung ke live @{host} (read-only)");
                let _ = proxy.send_event(UserEvent::Refresh);
                loop {
                    if state.lock().unwrap().generation != generation {
                        return;
                    }
                    match stream.next_event().await {
                        Ok(TikTokLiveEvent::Chat(msg)) => {
                            let (handle, nickname, avatar) = match &msg.user {
                                Some(u) => (
                                    u.unique_id.trim_start_matches('@').to_string(),
                                    u.nickname.clone(),
                                    u.avatar_thumb
                                        .as_ref()
                                        .and_then(|a| a.url_list.first().cloned())
                                        .unwrap_or_default(),
                                ),
                                None => (String::new(), String::new(), String::new()),
                            };
                            println!("[komen] @{handle}: {}", msg.comment);
                            let added = state.lock().unwrap().add_comment(&handle, &nickname, &avatar, &msg.comment);
                            if added {
                                save_data(&state.lock().unwrap().data);
                            }
                            let _ = proxy.send_event(UserEvent::Refresh);
                        }
                        Ok(TikTokLiveEvent::LiveEnded(_)) | Ok(TikTokLiveEvent::Disconnected) => {
                            let mut s = state.lock().unwrap();
                            if s.generation == generation {
                                s.status = "ended".into();
                            }
                            println!("[live] Live berakhir / terputus.");
                            let _ = proxy.send_event(UserEvent::Refresh);
                            return;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            println!("[info] Stream error: {e}");
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let low = msg.to_lowercase();
                if low.contains("not live") || low.contains("offline") || low.contains("not online") || low.contains("not found") {
                    let mut s = state.lock().unwrap();
                    if s.generation == generation {
                        s.status = "error".into();
                        s.error = format!("@{host} sedang tidak live. Cek link/username host-nya.");
                    }
                    let _ = proxy.send_event(UserEvent::Refresh);
                    return;
                }
                if attempts >= 3 {
                    let mut s = state.lock().unwrap();
                    if s.generation == generation {
                        s.status = "error".into();
                        s.error = format!("Gagal connect ke live @{host}: {msg}");
                    }
                    let _ = proxy.send_event(UserEvent::Refresh);
                    return;
                }
                println!("[info] Connect gagal ({msg}), coba lagi 5 detik... ({attempts}/3)");
            }
        }
        if attempts >= 3 {
            let mut s = state.lock().unwrap();
            if s.generation == generation {
                s.status = "error".into();
                s.error = "Koneksi live terputus berulang kali.".into();
            }
            let _ = proxy.send_event(UserEvent::Refresh);
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        if state.lock().unwrap().generation != generation {
            return;
        }
    }
}

async fn run_mock(state: Shared, proxy: tao::event_loop::EventLoopProxy<UserEvent>, generation: u64) {
    let samples = [
        ("andi.affiliate", "Andi", "fb kak"),
        ("budi.shop", "Budi", "halo semua"),
        ("citra.store", "Citra", "9999 amanah"),
        ("andi.affiliate", "Andi", "999"),
        ("dodi.jualan", "Dodi", "done ya follback"),
        ("eka.promo", "Eka", "salam kenal"),
        ("fani.olshop", "Fani", "fb done"),
    ];
    {
        let mut s = state.lock().unwrap();
        s.status = "live".into();
        s.host = "mock".into();
    }
    let _ = proxy.send_event(UserEvent::Refresh);
    for (h, n, c) in samples {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if state.lock().unwrap().generation != generation {
            return;
        }
        println!("[mock-komen] @{h}: {c}");
        state.lock().unwrap().add_comment(h, n, "", c);
        let _ = proxy.send_event(UserEvent::Refresh);
    }
}

fn main() {
    let mock = std::env::args().any(|a| a == "--mock");
    let state: Shared = Arc::new(Mutex::new(App {
        data: load_data(),
        status: "idle".into(),
        host: String::new(),
        comments: 0,
        error: String::new(),
        generation: 0,
        ready: HashSet::new(),
        last_action: Vec::new(),
    }));
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let main_window = WindowBuilder::new()
        .with_title("Mega Follow")
        .with_inner_size(tao::dpi::LogicalSize::new(1340.0, 900.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(1020.0, 640.0))
        .build(&event_loop)
        .expect("window");
    // Satu WebContext bersama: login, cookie, dan HTTP cache dipakai
    // bareng semua webview, jadi slot preload tidak login ulang dan
    // aset TikTok tidak diunduh ulang tiap profil.
    let mut context = WebContext::new(None);
    let ipc_proxy = proxy.clone();
    let main_view = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(include_str!("ui.html"))
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&main_window)
        .expect("webview utama");

    // Enam slot tile dibuat sekali di awal sebagai child webview
    // tersembunyi: 4 lane grid + 2 preload (mode ringan 2 lane =
    // 2 tampil + 2 preload, sisanya cache). Biaya init WebView2
    // dibayar di startup, bukan saat target pertama muncul.
    let lanes = state.lock().unwrap().data.lanes.clamp(1, 6);
    let mut pool = Pool { slots: Vec::new(), lanes, rects: Vec::new() };
    for idx in 0..6 {
        let load_proxy = proxy.clone();
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_url("about:blank")
            .with_visible(false)
            .with_bounds(wry::Rect {
                position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(),
                size: wry::dpi::LogicalSize::new(10.0, 10.0).into(),
            })
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Finished) {
                    let _ = load_proxy.send_event(UserEvent::ProfileLoaded(idx, url));
                }
            })
            .build_as_child(&main_window);
        match view {
            Ok(view) => pool.slots.push(Slot { view, handle: None, shown: None }),
            Err(e) => eprintln!("[error] tile slot {idx}: {e}"),
        }
    }
    // Preload langsung target terdepan dari antrean tersimpan;
    // kalau kosong, warm-up cache/DNS/sesi lewat homepage TikTok.
    let queue = state.lock().unwrap().queue_handles();
    if queue.is_empty() {
        if let Some(slot) = pool.slots.first() {
            println!("[tile] warm-up cache TikTok di background");
            let _ = slot.view.load_url("https://www.tiktok.com/");
        }
    } else {
        pool.reconcile(&queue, &state);
    }
    let _context = context; // jaga WebContext tetap hidup selama app jalan

    event_loop.run(move |event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Refresh) => {
                // Target baru masuk: preload jalan sendiri di background
                // tanpa mencuri fokus dari jendela yang sedang dipakai.
                let queue = state.lock().unwrap().queue_handles();
                pool.reconcile(&queue, &state);
                render(&main_view, &state);
            }
            Event::UserEvent(UserEvent::ProfileLoaded(idx, url)) => {
                if let Some(handle) = pool.slots.get(idx).and_then(|s| s.handle.clone()) {
                    if url.to_lowercase().contains(&format!("/@{}", handle.to_lowercase())) {
                        println!("[tile] @{handle} siap (slot {idx})");
                        state.lock().unwrap().ready.insert(handle.to_lowercase());
                        render(&main_view, &state);
                    }
                }
            }
            Event::UserEvent(UserEvent::Ipc(msg)) => {
                let data: serde_json::Value = serde_json::from_str(&msg).unwrap_or_default();
                let cmd = data["cmd"].as_str().unwrap_or("");
                match cmd {
                    "ready" => {}
                    "start" => {
                        let host = parse_host(data["host"].as_str().unwrap_or(""));
                        if host.is_empty() {
                            return;
                        }
                        let generation = {
                            let mut s = state.lock().unwrap();
                            s.host = host.clone();
                            s.status = "connecting".into();
                            s.error.clear();
                            s.comments = 0;
                            s.generation += 1;
                            s.generation
                        };
                        println!("[bridge] Mulai membaca live @{host}");
                        let (st, px) = (state.clone(), proxy.clone());
                        if mock {
                            runtime.spawn(run_mock(st, px, generation));
                        } else {
                            runtime.spawn(run_reader(st, px, host, generation));
                        }
                    }
                    "stop" => {
                        let mut s = state.lock().unwrap();
                        s.generation += 1;
                        s.status = "idle".into();
                    }
                    "done" | "skip" => {
                        let handle = data["handle"].as_str().map(|h| h.to_string())
                            .or_else(|| state.lock().unwrap().queue_handles().into_iter().next());
                        if let Some(handle) = handle {
                            let mut s = state.lock().unwrap();
                            if s.mark(&handle, cmd == "done") {
                                save_data(&s.data);
                            }
                        }
                    }
                    "batchDone" | "batchSkip" => {
                        let mut s = state.lock().unwrap();
                        let done = s.batch_mark(cmd == "batchDone");
                        if !done.is_empty() {
                            println!("[batch] {} target ditandai {}", done.len(),
                                if cmd == "batchDone" { "sudah follow" } else { "skip" });
                            save_data(&s.data);
                        }
                    }
                    "undo" => {
                        let mut s = state.lock().unwrap();
                        if s.undo_last() {
                            save_data(&s.data);
                        }
                    }
                    "lanes" => {
                        let v = data["value"].as_u64().unwrap_or(4).clamp(1, 6) as usize;
                        pool.lanes = v;
                        let mut s = state.lock().unwrap();
                        s.data.lanes = v;
                        save_data(&s.data);
                    }
                    "rects" => {
                        if let Some(arr) = data["rects"].as_array() {
                            pool.rects = arr.iter().filter_map(|r| {
                                let a = r.as_array()?;
                                Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?,
                                      a.get(2)?.as_f64()?, a.get(3)?.as_f64()?))
                            }).collect();
                        }
                    }
                    "reload" => pool.reload(&state, data["handle"].as_str()),
                    "account" => {
                        let mut s = state.lock().unwrap();
                        if let Some(i) = data["index"].as_u64() {
                            if (i as usize) < s.data.accounts.len() {
                                s.data.active = i as usize;
                                save_data(&s.data);
                            }
                        }
                    }
                    "addAccount" => {
                        let name = data["name"].as_str().unwrap_or("").trim().to_string();
                        if !name.is_empty() {
                            let mut s = state.lock().unwrap();
                            s.data.accounts.push(Account { name, limit: 30, pace: 20, targets: Vec::new() });
                            s.data.active = s.data.accounts.len() - 1;
                            save_data(&s.data);
                        }
                    }
                    "limit" => {
                        let mut s = state.lock().unwrap();
                        s.acc().limit = data["value"].as_u64().unwrap_or(30).clamp(1, 500) as u32;
                        save_data(&s.data);
                    }
                    "pace" => {
                        let mut s = state.lock().unwrap();
                        s.acc().pace = data["value"].as_u64().unwrap_or(20).min(600) as u32;
                        save_data(&s.data);
                    }
                    "nextTemplate" => {
                        let mut s = state.lock().unwrap();
                        s.data.tpl = (s.data.tpl + 1) % TEMPLATES.len();
                        save_data(&s.data);
                    }
                    "match" => {
                        let text = data["text"].as_str().unwrap_or("").to_lowercase();
                        let set: HashSet<String> = text
                            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                            .filter(|s| s.len() >= 2)
                            .map(|s| s.trim_start_matches('@').to_string())
                            .collect();
                        let mut s = state.lock().unwrap();
                        for t in s.acc().targets.iter_mut() {
                            if t.status == "follow" && set.contains(&t.handle.to_lowercase()) {
                                t.status = "followback".into();
                            }
                        }
                        save_data(&s.data);
                    }
                    _ => {}
                }
                // Tile selesai/batch beres: lane refill dari preload
                // (swap bounds), slot bebas preload target berikutnya.
                let queue = state.lock().unwrap().queue_handles();
                pool.reconcile(&queue, &state);
                if cmd != "rects" {
                    render(&main_view, &state);
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } => {
                if window_id == main_window.id() {
                    save_data(&state.lock().unwrap().data);
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_filter_dedupe() {
        let mut app = App {
            data: Data::default(),
            status: "live".into(),
            host: "mock".into(),
            comments: 0,
            error: String::new(),
            generation: 1,
            ready: HashSet::new(),
            last_action: Vec::new(),
        };
        assert!(app.add_comment("andi", "Andi", "", "fb kak"));
        assert!(!app.add_comment("andi", "Andi", "", "999"), "duplikat ditolak");
        assert!(!app.add_comment("budi", "Budi", "", "halo semua"));
        assert!(app.add_comment("citra", "Citra", "", "9999 amanah"));
        let v = app.view();
        assert_eq!(v["queue"], 2);
        assert_eq!(v["next"]["handle"], "andi");
    }

    #[test]
    fn dedupe_persisten_antar_sesi() {
        // Sesi 1: andi masuk, difollow; citra masuk, diskip.
        let mut app = App {
            data: Data::default(),
            status: "live".into(),
            host: "mock".into(),
            comments: 0,
            error: String::new(),
            generation: 1,
            ready: HashSet::new(),
            last_action: Vec::new(),
        };
        assert!(app.add_comment("andi", "Andi", "", "fb"));
        assert!(app.add_comment("citra", "Citra", "", "999"));
        app.acc().targets[0].status = "follow".into();
        app.acc().targets[1].status = "skip".into();
        // Simpan + muat ulang seperti restart app / live berikutnya.
        let saved = serde_json::to_string(&app.data).unwrap();
        let mut app2 = App {
            data: serde_json::from_str(&saved).unwrap(),
            status: "live".into(),
            host: "live-lain".into(),
            comments: 0,
            error: String::new(),
            generation: 2,
            ready: HashSet::new(),
            last_action: Vec::new(),
        };
        assert!(!app2.add_comment("andi", "Andi", "", "fb lagi"), "sudah difollow tidak masuk lagi");
        assert!(!app2.add_comment("ANDI", "Andi", "", "999"), "beda kapital tetap duplikat");
        assert!(!app2.add_comment("citra", "Citra", "", "done"), "sudah diskip tidak masuk lagi");
        assert!(app2.add_comment("dodi", "Dodi", "", "fb"), "username baru tetap masuk");
        assert_eq!(app2.view()["queue"], 1);
    }

    #[test]
    fn plan_slots_preload_tanpa_reload() {
        let q = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let slots = |a: Option<&str>, b: Option<&str>| {
            vec![a.map(|s| s.to_string()), b.map(|s| s.to_string())]
        };
        // A tampil, B preload; Space -> B tampil, slot A preload C.
        assert_eq!(plan_slots(&slots(Some("a"), Some("b")), &q(&["b", "c"]), 2), slots(Some("c"), Some("b")));
        // Sudah sesuai -> tidak ada yang berubah (nol reload).
        assert_eq!(plan_slots(&slots(Some("a"), Some("b")), &q(&["a", "b"]), 2), slots(Some("a"), Some("b")));
        // Awal kosong -> isi dua terdepan.
        assert_eq!(plan_slots(&slots(None, None), &q(&["a", "b", "c"]), 2), slots(Some("a"), Some("b")));
        // Satu target tersisa -> slot lain simpan cache lama.
        assert_eq!(plan_slots(&slots(Some("a"), Some("b")), &q(&["b"]), 2), slots(Some("a"), Some("b")));
        // Antrean kosong -> cache dipertahankan, tidak unload.
        assert_eq!(plan_slots(&slots(Some("a"), Some("b")), &q(&[]), 2), slots(Some("a"), Some("b")));
        // Limit lanes+2: 6 slot, 4 tampil + 2 preload, sisanya antre.
        let six = vec![Some("a".into()), Some("b".into()), Some("c".into()),
                       Some("d".into()), Some("e".into()), Some("f".into())];
        assert_eq!(plan_slots(&six, &q(&["c", "d", "e", "f", "g", "h", "i"]), 6),
                   vec![Some("g".into()), Some("h".into()), Some("c".into()),
                        Some("d".into()), Some("e".into()), Some("f".into())]);
        // Ganti akun: dua-duanya diganti target akun baru.
        assert_eq!(plan_slots(&slots(Some("a"), Some("b")), &q(&["x", "y"]), 2), slots(Some("x"), Some("y")));
    }

    #[test]
    fn batch_dan_undo() {
        let mut app = App {
            data: Data::default(), status: "live".into(), host: "mock".into(),
            comments: 0, error: String::new(), generation: 1,
            ready: HashSet::new(), last_action: Vec::new(),
        };
        for h in ["a", "b", "c", "d", "e", "f"] {
            assert!(app.add_comment(h, h, "", "fb"));
        }
        // Space: 4 tile tampil beres sekaligus, antrean sisa e,f.
        assert_eq!(app.batch_mark(true), vec!["a", "b", "c", "d"]);
        assert_eq!(app.queue_handles(), vec!["e", "f"]);
        assert_eq!(app.view()["today"], 4);
        // Urungkan mengembalikan batch ke antrean urutan semula.
        assert!(app.undo_last());
        assert_eq!(app.queue_handles(), vec!["a", "b", "c", "d", "e", "f"]);
        // ✓ per tile menandai handle spesifik, bukan yang pertama.
        assert!(app.mark("c", true));
        assert_eq!(app.queue_handles(), vec!["a", "b", "d", "e", "f"]);
        assert!(app.mark("a", false));
        assert_eq!(app.queue_handles(), vec!["b", "d", "e", "f"]);
    }

    #[test]
    fn parse_host_variants() {
        assert_eq!(parse_host("https://www.tiktok.com/@namahost/live"), "namahost");
        assert_eq!(parse_host("@namahost"), "namahost");
        assert_eq!(parse_host("namahost"), "namahost");
    }
}
