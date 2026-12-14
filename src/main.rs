//! Mega Follow — satu app simple.
//! 1) Tempel link live / username host sekali, klik Mulai.
//! 2) Komen fb/999/done/follback masuk antrean sendiri (read-only, tanpa login).
//! 3) Satu kartu target besar; Buka & Follow membuka profil di webview
//!    tertanam, user tap Follow MANUAL. Tidak ada klik otomatis,
//!    tidak ada injeksi script ke TikTok, tidak ada cookie harvesting.

use piratetok_live_rs::structs::TikTokLiveEvent;
use piratetok_live_rs::TikTokLive;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Window, WindowBuilder, WindowId},
};
use wry::{WebView, WebViewBuilder};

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

#[derive(Clone, Serialize, Deserialize)]
struct Data {
    active: usize,
    tpl: usize,
    accounts: Vec<Account>,
}

impl Default for Data {
    fn default() -> Self {
        let mk = |name: &str| Account { name: name.into(), limit: 30, pace: 20, targets: Vec::new() };
        Data { active: 0, tpl: 0, accounts: vec![mk("Tyan @tyan0432"), mk("SemenitTau"), mk("lilache07")] }
    }
}

struct App {
    data: Data,
    status: String,
    host: String,
    comments: u64,
    error: String,
    generation: u64,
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
    fn view(&self) -> serde_json::Value {
        let acc = &self.data.accounts[self.data.active.min(self.data.accounts.len() - 1)];
        let today = today_string();
        let next = acc.targets.iter().find(|t| t.status == "antri");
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
                "handle": t.handle, "nickname": t.nickname, "avatar": t.avatar, "comment": t.comment })),
            "rows": acc.targets.iter().rev().take(200).map(|t| serde_json::json!({
                "handle": t.handle, "status": t.status, "comment": t.comment })).collect::<Vec<_>>(),
        })
    }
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
    std::fs::read_to_string(data_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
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
    }));
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let main_window = WindowBuilder::new()
        .with_title("Mega Follow")
        .with_inner_size(tao::dpi::LogicalSize::new(760.0, 820.0))
        .build(&event_loop)
        .expect("window");
    let ipc_proxy = proxy.clone();
    let main_view = WebViewBuilder::new()
        .with_html(include_str!("ui.html"))
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&main_window)
        .expect("webview utama");

    let mut profile: Option<(Window, WebView)> = None;
    let mut profile_id: Option<WindowId> = None;

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Refresh) => {
                let view = state.lock().unwrap().view();
                let _ = main_view.evaluate_script(&format!("window.render({view})"));
            }
            Event::UserEvent(UserEvent::Ipc(msg)) => {
                let data: serde_json::Value = serde_json::from_str(&msg).unwrap_or_default();
                let cmd = data["cmd"].as_str().unwrap_or("");
                match cmd {
                    "ready" => {
                        let view = state.lock().unwrap().view();
                        let _ = main_view.evaluate_script(&format!("window.render({view})"));
                    }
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
                    "open" => {
                        let handle = {
                            let s = state.lock().unwrap();
                            let acc = &s.data.accounts[s.data.active.min(s.data.accounts.len() - 1)];
                            acc.targets.iter().find(|t| t.status == "antri").map(|t| t.handle.clone())
                        };
                        if let Some(handle) = handle {
                            let url = format!("https://www.tiktok.com/@{handle}");
                            match &profile {
                                Some((win, view)) => {
                                    let _ = view.load_url(&url);
                                    win.set_focus();
                                }
                                None => {
                                    // Webview tertanam: user login TikTok web di sini
                                    // dan tap Follow MANUAL. Tanpa injeksi script,
                                    // tanpa membaca cookie sesi user.
                                    match WindowBuilder::new()
                                        .with_title("TikTok — tap Follow manual")
                                        .with_inner_size(tao::dpi::LogicalSize::new(520.0, 860.0))
                                        .build(target)
                                    {
                                        Ok(win) => {
                                            profile_id = Some(win.id());
                                            match WebViewBuilder::new().with_url(&url).build(&win) {
                                                Ok(view) => profile = Some((win, view)),
                                                Err(e) => eprintln!("[error] webview profil: {e}"),
                                            }
                                        }
                                        Err(e) => eprintln!("[error] jendela profil: {e}"),
                                    }
                                }
                            }
                        }
                    }
                    "done" | "skip" => {
                        {
                            let mut s = state.lock().unwrap();
                            let today = today_string();
                            if let Some(t) = s.acc().targets.iter_mut().find(|t| t.status == "antri") {
                                if cmd == "done" {
                                    t.status = "follow".into();
                                    t.followed_on = today;
                                } else {
                                    t.status = "skip".into();
                                }
                            }
                            save_data(&s.data);
                        }
                    }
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
                let view = state.lock().unwrap().view();
                let _ = main_view.evaluate_script(&format!("window.render({view})"));
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } => {
                if Some(window_id) == profile_id {
                    profile = None;
                    profile_id = None;
                } else if window_id == main_window.id() {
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
        };
        assert!(!app2.add_comment("andi", "Andi", "", "fb lagi"), "sudah difollow tidak masuk lagi");
        assert!(!app2.add_comment("ANDI", "Andi", "", "999"), "beda kapital tetap duplikat");
        assert!(!app2.add_comment("citra", "Citra", "", "done"), "sudah diskip tidak masuk lagi");
        assert!(app2.add_comment("dodi", "Dodi", "", "fb"), "username baru tetap masuk");
        assert_eq!(app2.view()["queue"], 1);
    }

    #[test]
    fn parse_host_variants() {
        assert_eq!(parse_host("https://www.tiktok.com/@namahost/live"), "namahost");
        assert_eq!(parse_host("@namahost"), "namahost");
        assert_eq!(parse_host("namahost"), "namahost");
    }
}
