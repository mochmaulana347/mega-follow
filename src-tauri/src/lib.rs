//! Mega Follow — Tauri v2.
//! 1) Tempel link live / username host sekali, klik Mulai.
//! 2) Komen fb/999/done/follback masuk antrean sendiri (read-only, tanpa login).
//! 3) Tile profil TikTok asli (default 1 tile, +preload); user tap
//!    Follow MANUAL. Script observasi kecil hanya mendeteksi klik
//!    user (isTrusted) + perubahan tombol jadi Following, lalu tile
//!    otomatis lanjut ke akun berikutnya. Tidak ada klik otomatis,
//!    tidak ada cookie harvesting.
//! 4) Login persisten: semua webview berbagi satu data_directory tetap di
//!    folder data aplikasi (%APPDATA%\\com.moga.megafollow), dan data
//!    antrean/dedupe di folder yang sama. Installer/update tidak
//!    menyentuh folder itu, jadi login tidak hilang tiap update.

use piratetok_live_rs::structs::TikTokLiveEvent;
use piratetok_live_rs::TikTokLive;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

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
    /// Multi-login tracker: id folder profil webview per akun +
    /// snapshot following/followers per akun.
    #[serde(default)]
    id: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    following_snap: Vec<String>,
    #[serde(default)]
    followers_snap: Vec<String>,
    #[serde(default)]
    snapshot_date: String,
    #[serde(default)]
    prev_notfb: Option<usize>,
    #[serde(default)]
    following_count: Option<u64>,
    #[serde(default)]
    followers_count: Option<u64>,
}

impl Account {
    fn new(name: &str) -> Self {
        let username = own_handle(name);
        Account {
            name: name.into(), limit: 30, pace: 20, targets: Vec::new(),
            id: username.to_lowercase(), username,
            following_snap: Vec::new(), followers_snap: Vec::new(),
            snapshot_date: String::new(), prev_notfb: None,
            following_count: None, followers_count: None,
        }
    }
    fn notfb(&self) -> Vec<(String, String)> {
        let followers: HashSet<String> = self.followers_snap.iter()
            .map(|h| h.to_lowercase()).collect();
        let mut dates: std::collections::HashMap<String, String> = Default::default();
        for t in &self.targets {
            if t.status == "follow" || t.status == "followback" {
                dates.insert(t.handle.to_lowercase(), t.followed_on.clone());
            }
        }
        let mut handles = self.following_snap.clone();
        for t in &self.targets {
            if t.status == "follow" && !handles.iter().any(|h| h.eq_ignore_ascii_case(&t.handle)) {
                handles.push(t.handle.clone());
            }
        }
        let mut list: Vec<(String, String)> = handles.into_iter()
            .filter(|h| !followers.contains(&h.to_lowercase()))
            .map(|h| { let d = dates.get(&h.to_lowercase()).cloned().unwrap_or_default(); (h, d) })
            .collect();
        list.sort_by(|a, b| match (a.1.is_empty(), b.1.is_empty()) {
            (false, false) => a.1.cmp(&b.1),
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => a.0.to_lowercase().cmp(&b.0.to_lowercase()),
        });
        list
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct FollowLog {
    time: String,
    account: String,
    target: String,
    button_changed: bool,
    count_before: Option<u64>,
    count_after: Option<u64>,
    result: String, // berhasil|ditolak|belum-terverifikasi|unfollow
}

fn default_lanes() -> usize { 1 }

#[derive(Clone, Serialize, Deserialize)]
struct Data {
    active: usize,
    tpl: usize,
    #[serde(default = "default_lanes")]
    lanes: usize,
    /// Migrasi v2.1: sekali saja paksa mode 1 tile (permintaan user).
    #[serde(default)]
    v21_one_tile: bool,
    /// Snapshot daftar following/followers akun sendiri (impor manual
    /// dari halaman profil; daftar web TikTok tidak selalu terbaca).
    #[serde(default)]
    following_snapshot: Vec<String>,
    #[serde(default)]
    followers_snapshot: Vec<String>,
    #[serde(default)]
    snapshot_date: String,
    /// Log diagnostik follow manual buat dipelajari user sendiri.
    #[serde(default)]
    follow_log: Vec<FollowLog>,
    accounts: Vec<Account>,
}

impl Default for Data {
    fn default() -> Self {
        let mk = |name: &str| Account::new(name);
        Data { active: 0, tpl: 0, lanes: 1, v21_one_tile: true, following_snapshot: Vec::new(), followers_snapshot: Vec::new(), snapshot_date: String::new(), follow_log: Vec::new(), accounts: vec![mk("Tyan @tyan0432"), mk("SemenitTau"), mk("lilache07")] }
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
    /// Bukti follow berhasil: following count akun sendiri (publik,
    /// read-only). Tombol Following saja bukan bukti — follow bisa
    /// gagal diam-diam, delta count yang membuktikan.
    following: Option<u64>,
    following_baseline: Option<u64>,
    following_handle: String,
    last_follow_status: String,
    /// (handle target, count sebelum follow) menunggu verifikasi.
    pending_check: Option<(String, u64)>,
    /// Handle yang dibuka dari tracker buat unfollow manual:
    /// sinyal "already" diabaikan supaya tidak langsung lanjut.
    suppress_already: HashSet<String>,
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
            "following": self.following,
            "followingDelta": match (self.following, self.following_baseline) {
                (Some(now), Some(base)) => Some(now as i64 - base as i64),
                _ => None,
            },
            "followingHandle": self.following_handle,
            "lastFollowStatus": self.last_follow_status,
            "queueList": acc.targets.iter().filter(|t| t.status == "antri").take(14).map(|t| serde_json::json!({
                "handle": t.handle, "nickname": t.nickname, "avatar": t.avatar, "comment": t.comment,
                "ready": self.ready.contains(&t.handle.to_lowercase()) })).collect::<Vec<_>>(),
            "tracker": tracker_list(&self.data, acc),
            "followLog": self.data.follow_log.iter().rev().take(100).map(|l| serde_json::json!({
                "time": l.time, "account": l.account, "target": l.target,
                "buttonChanged": l.button_changed, "before": l.count_before,
                "after": l.count_after, "result": l.result })).collect::<Vec<_>>(),
            "dashboards": self.data.accounts.iter().enumerate().map(|(i, a)| {
                let notfb = a.notfb();
                serde_json::json!({
                    "index": i, "name": a.name, "username": a.username,
                    "active": i == self.data.active,
                    "followingCount": a.following_count,
                    "followersCount": a.followers_count,
                    "notfbCount": notfb.len(),
                    "delta": a.prev_notfb.map(|p| notfb.len() as i64 - p as i64),
                    "snapshotDate": a.snapshot_date,
                    "followingSnap": a.following_snap.len(),
                    "followersSnap": a.followers_snap.len(),
                    "list": notfb.into_iter().take(100).map(|(h, d)|
                        serde_json::json!({"handle": h, "since": d})).collect::<Vec<_>>(),
                })
            }).collect::<Vec<_>>(),
            "snapshotDate": self.data.snapshot_date,
            "followingSnap": self.data.following_snapshot.len(),
            "followersSnap": self.data.followers_snapshot.len(),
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

fn load_data(path: &PathBuf) -> Data {
    let mut data: Data = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if !data.v21_one_tile {
        data.lanes = 1;
        data.v21_one_tile = true;
    }
    if ![1, 2, 4].contains(&data.lanes) {
        data.lanes = 1;
    }
    for acc in &mut data.accounts {
        if acc.username.is_empty() { acc.username = own_handle(&acc.name); }
        if acc.id.is_empty() { acc.id = acc.username.to_lowercase(); }
    }
    if data.accounts.is_empty() { data.accounts.push(Account::new("SemenitTau")); }
    let active = data.active.min(data.accounts.len() - 1);
    if data.accounts[active].following_snap.is_empty() && !data.following_snapshot.is_empty() {
        data.accounts[active].following_snap = data.following_snapshot.clone();
        data.accounts[active].followers_snap = data.followers_snapshot.clone();
        data.accounts[active].snapshot_date = data.snapshot_date.clone();
    }
    data
}

fn save_data(path: &PathBuf, data: &Data) {
    if let Ok(s) = serde_json::to_string_pretty(data) {
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let _ = std::fs::write(path, s);
    }
}

/// Migrasi data versi lama (mega-follow-data.json di samping exe / cwd)
/// ke folder data tetap, sekali saja kalau file baru belum ada.
fn migrate_old_data(new_path: &PathBuf) {
    if new_path.exists() { return; }
    let mut candidates = vec![PathBuf::from("mega-follow-data.json")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() { candidates.push(dir.join("mega-follow-data.json")); }
    }
    for old in candidates {
        if old.exists() {
            if let Some(dir) = new_path.parent() { let _ = std::fs::create_dir_all(dir); }
            if std::fs::copy(&old, new_path).is_ok() {
                println!("[data] migrasi data lama dari {}", old.display());
                return;
            }
        }
    }
}



/// Daftar belum-followback: (following snapshot ∪ target lokal yang
/// sudah difollow) − followers snapshot, urut terlama dulu.
/// Tanggal dari data lokal kalau ada.
fn tracker_list(data: &Data, acc: &Account) -> Vec<serde_json::Value> {
    let followers_src = if acc.followers_snap.is_empty() { &data.followers_snapshot } else { &acc.followers_snap };
    let followers: HashSet<String> = followers_src.iter()
        .map(|h| h.to_lowercase()).collect();
    let mut dates: std::collections::HashMap<String, String> = Default::default();
    for t in &acc.targets {
        if t.status == "follow" || t.status == "followback" {
            dates.insert(t.handle.to_lowercase(), t.followed_on.clone());
        }
    }
    let mut handles: Vec<String> = if acc.following_snap.is_empty() { data.following_snapshot.clone() } else { acc.following_snap.clone() };
    for t in &acc.targets {
        if t.status == "follow" && !handles.iter().any(|h| h.eq_ignore_ascii_case(&t.handle)) {
            handles.push(t.handle.clone());
        }
    }
    let mut list: Vec<(String, String)> = handles.into_iter()
        .filter(|h| !followers.contains(&h.to_lowercase()))
        .map(|h| {
            let d = dates.get(&h.to_lowercase()).cloned().unwrap_or_default();
            (h, d)
        })
        .collect();
    list.sort_by(|a, b| {
        match (a.1.is_empty(), b.1.is_empty()) {
            (false, false) => a.1.cmp(&b.1),
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => a.0.to_lowercase().cmp(&b.0.to_lowercase()),
        }
    });
    list.into_iter().take(200).map(|(h, d)| serde_json::json!({
        "handle": h, "since": d })).collect()
}

/// Username akun sendiri dari nama akun pencatatan terpilih
/// ("Tyan @tyan0432" -> tyan0432, "SemenitTau" -> semenitau).
fn own_handle(account_name: &str) -> String {
    if let Some(pos) = account_name.find('@') {
        return parse_host(&account_name[pos..]);
    }
    parse_host(account_name)
}

/// Ambil followingCount dari HTML profil publik TikTok.
fn parse_count_field(html: &str, field: &str) -> Option<u64> {
    let needle = format!("\"{field}\":");
    let mut rest = html;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos + needle.len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return digits.parse().ok();
        }
        rest = after;
    }
    None
}

fn parse_following_count(html: &str) -> Option<u64> {
    parse_count_field(html, "followingCount")
}

/// Refresh Following/Followers count semua akun dashboard (publik).
fn refresh_all_counts(handle: tauri::AppHandle) {
    std::thread::spawn(move || {
        let usernames: Vec<String> = {
            let m = handle.state::<Managed>();
            let s = m.app.lock().unwrap();
            s.data.accounts.iter().map(|a| a.username.clone()).collect()
        };
        for username in usernames {
            if username.is_empty() { continue; }
            let html = ureq::get(&format!("https://www.tiktok.com/@{username}"))
                .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130 Safari/537.36")
                .timeout(std::time::Duration::from_secs(12))
                .call().ok().and_then(|r| r.into_string().ok());
            if let Some(html) = html {
                let m = handle.state::<Managed>();
                let mut s = m.app.lock().unwrap();
                if let Some(acc) = s.data.accounts.iter_mut()
                    .find(|a| a.username.eq_ignore_ascii_case(&username)) {
                    acc.following_count = parse_count_field(&html, "followingCount");
                    acc.followers_count = parse_count_field(&html, "followerCount");
                }
            }
        }
        persist(&handle);
        render(&handle);
    });
}

/// Baca following count akun sendiri (publik, read-only, tanpa
/// cookie/token) di thread latar, lalu update status + render.
fn refresh_following(handle: tauri::AppHandle, verify: bool) {
    std::thread::spawn(move || {
        if verify {
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        let own = {
            let m = handle.state::<Managed>();
            let s = m.app.lock().unwrap();
            own_handle(&s.data.accounts[s.data.active.min(s.data.accounts.len() - 1)].name)
        };
        if own.is_empty() { return; }
        let count = ureq::get(&format!("https://www.tiktok.com/@{own}"))
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130 Safari/537.36")
            .timeout(std::time::Duration::from_secs(12))
            .call()
            .ok()
            .and_then(|r| r.into_string().ok())
            .and_then(|html| parse_following_count(&html));
        {
            let m = handle.state::<Managed>();
            let mut s = m.app.lock().unwrap();
            if s.following_handle != own {
                s.following_handle = own.clone();
                s.following_baseline = None;
                s.pending_check = None;
            }
            match count {
                Some(now) => {
                    if s.following_baseline.is_none() {
                        s.following_baseline = Some(now);
                    }
                    if let Some((target, before)) = s.pending_check.take() {
                        let account = s.data.accounts[s.data.active.min(s.data.accounts.len() - 1)].username.clone();
                        s.data.follow_log.push(FollowLog {
                            time: today_string(), account, target: target.clone(),
                            button_changed: true, count_before: Some(before),
                            count_after: Some(now),
                            result: if now > before { "berhasil".into() }
                                else if now < before { "unfollow".into() }
                                else { "ditolak".into() },
                        });
                        if s.data.follow_log.len() > 500 {
                            let excess = s.data.follow_log.len() - 500;
                            s.data.follow_log.drain(..excess);
                        }
                        s.last_follow_status = if now != before {
                            format!("✓ @{target} terverifikasi — following {before} → {now}")
                        } else {
                            format!("⚠ @{target} following tetap {now} — mungkin gagal diam-diam atau delay, cek lagi nanti")
                        };
                    }
                    s.following = Some(now);
                    println!("[following] @{own} following={now}");
                }
                None => {
                    s.following = None;
                    println!("[following] @{own} tidak terbaca");
                }
            }
        }
        persist(&handle);
        render(&handle);
    });
}

/// Catat count sebelum follow buat diverifikasi setelahnya.
fn note_pending_check(handle: &tauri::AppHandle, target: &str) {
    let m = handle.state::<Managed>();
    let mut s = m.app.lock().unwrap();
    if let Some(now) = s.following {
        s.pending_check = Some((target.to_string(), now));
        s.last_follow_status = format!("memverifikasi follow @{target}…");
    } else {
        s.last_follow_status = format!("follow @{target} ditandai — following count tidak terbaca, belum terverifikasi");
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



/// Script observasi di tile profil. TIDAK pernah mengklik apa pun:
/// hanya mendengar klik asli user (isTrusted) pada tombol Follow dan
/// mengamati tombol berubah jadi Following/Friends, lalu memberi
/// sinyal ke Rust lewat navigasi ke domain penanda yang dicegat
/// on_navigation. Akun yang sudah difollow langsung disinyalkan
/// "already" supaya tile lanjut tanpa loop.
const FOLLOW_WATCH_JS: &str = r#"
(function(){
 if(window.__mfWatch) return; window.__mfWatch=1;
 var FOLLOW=['follow','follow back','ikuti','ikuti balik'];
 var DONE=['following','friends','mengikuti','teman'];
 function handle(){var m=location.pathname.match(/^\/@([A-Za-z0-9._]+)/);return m?m[1].toLowerCase():null}
 function btn(){
   var b=document.querySelector('[data-e2e="follow-button"]');
   if(b) return b;
   var els=document.querySelectorAll('button');
   for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim().toLowerCase();
     if(FOLLOW.indexOf(t)>=0||DONE.indexOf(t)>=0) return els[i];}
   return null;
 }
 function state(){var b=btn();if(!b)return null;
   var t=(b.textContent||'').trim().toLowerCase();
   if(DONE.indexOf(t)>=0)return 'done';
   if(FOLLOW.indexOf(t)>=0)return 'follow';
   return null;}
 var sentFor=null, clickedFor=null, clickAt=0, clickedUnfollow=null;
 function signal(kind,h){
   if(!h||sentFor===h+kind)return; sentFor=h+kind;
   location.href='https://megafollow.invalid/'+kind+'/'+encodeURIComponent(h);
 }
 function check(){
   var h=handle(); if(!h)return;
   var st=state(); if(!st)return;
   if(st==='done'){
     if(clickedFor===h) signal('followed',h);
     else if(clickedUnfollow!==h) signal('already',h);
   }
   if(st==='follow'&&clickedUnfollow===h) signal('unfollowed',h);
 }
 document.addEventListener('click',function(e){
   if(!e.isTrusted)return;
   var h=handle(); if(!h)return;
   var b=btn(); if(!b)return;
   if(b.contains(e.target)&&state()==='done'){ clickedUnfollow=h; }
   if(b.contains(e.target)&&state()==='follow'){
     clickedFor=h; clickAt=Date.now();
     // Fallback kalau DOM TikTok berubah dan teks tidak terdeteksi:
     // klik asli user pada Follow + jeda singkat = anggap beres.
     setTimeout(function(){ if(handle()===h&&clickedFor===h) signal('followed',h); },1400);
   }
 },true);
 new MutationObserver(function(){check()}).observe(document.documentElement,{subtree:true,childList:true,characterData:true});
 setInterval(check,700);
 check();
})();
"#;


/// Halaman login TikTok (modal QR) lebih tinggi dari tile/panel:
/// paksa modal bisa scroll dan tidak melebihi tinggi webview,
/// supaya barcode QR utuh terlihat. Hanya CSS, tanpa klik apa pun.
const LOGIN_FIT_JS: &str = r#"
(function(){
 if(window.__mfFit) return; window.__mfFit=1;
 var st=document.createElement('style');
 st.textContent='html,body{overflow-y:auto!important}'
  +'[class*="DivModal"],[class*="ModalContainer"],[class*="LoginContainer"],[class*="DivLogin"]'
  +'{max-height:98vh!important;overflow-y:auto!important}';
 (document.head||document.documentElement).appendChild(st);
})();
"#;

/// Parse sinyal dari script observasi: (jenis, handle).
fn parse_follow_signal(url: &str) -> Option<(&str, String)> {
    let rest = url.strip_prefix("https://megafollow.invalid/")?;
    let (kind, handle) = rest.split_once('/')?;
    if kind != "followed" && kind != "already" && kind != "unfollowed" { return None; }
    let handle: String = handle.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect();
    if handle.is_empty() { None } else { Some((kind, handle)) }
}

struct Slot {
    view: tauri::Webview,
    handle: Option<String>,
    shown: Option<(i64, i64, i64, i64)>,
}

struct Pool {
    slots: Vec<Slot>,
    lanes: usize,
    rects: Vec<(f64, f64, f64, f64)>,
}

impl Pool {
    fn reconcile(&mut self, queue: &[String], app: &Mutex<App>) {
        if self.slots.is_empty() { return; }
        let current: Vec<Option<String>> = self.slots.iter().map(|s| s.handle.clone()).collect();
        let plan = plan_slots(&current, queue, self.lanes + 2);
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if plan[i] != slot.handle {
                if let Some(handle) = &plan[i] {
                    app.lock().unwrap().ready.remove(&handle.to_lowercase());
                    println!("[tile] slot {i} memuat @{handle} di background");
                    if let Ok(url) = format!("https://www.tiktok.com/@{handle}").parse() {
                        let _ = slot.view.navigate(url);
                    }
                }
                slot.handle = plan[i].clone();
            }
        }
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
                        let _ = slot.view.set_position(tauri::LogicalPosition::new(x as f64, y as f64));
                        let _ = slot.view.set_size(tauri::LogicalSize::new(w as f64, h as f64));
                        let _ = slot.view.set_zoom(0.8);
                        let _ = slot.view.show();
                    }
                    None => { let _ = slot.view.hide(); }
                }
                slot.shown = target;
            }
        }
    }
    fn reload(&mut self, app: &Mutex<App>, only: Option<&str>) {
        for slot in &self.slots {
            if let Some(handle) = &slot.handle {
                if only.map(|h| h.eq_ignore_ascii_case(handle)).unwrap_or(true) {
                    app.lock().unwrap().ready.remove(&handle.to_lowercase());
                    if let Ok(url) = format!("https://www.tiktok.com/@{handle}").parse() {
                        let _ = slot.view.navigate(url);
                    }
                }
            }
        }
    }
}

struct Managed {
    app: Mutex<App>,
    pool: Mutex<Pool>,
    data_file: PathBuf,
    mock: bool,
    /// Panel chat live: webview hanya ada saat panel dibuka (lazy),
    /// ditutup = dihancurkan. Default tertutup biar ringan di T480.
    window: tauri::window::Window,
    webview_dir: PathBuf,
    chat: Mutex<Option<tauri::Webview>>,
    chat_host: Mutex<String>,
    /// Webview tracker multi-login: hanya satu, lazy, folder profil
    /// per akun; ditutup/ganti akun = dihancurkan.
    tracker_view: Mutex<Option<tauri::Webview>>,
    tracker_account: Mutex<Option<usize>>,
}

fn render(handle: &tauri::AppHandle) {
    let m = handle.state::<Managed>();
    let view = m.app.lock().unwrap().view();
    if let Some(main) = handle.get_webview("main") {
        let _ = main.eval(format!("window.render({view})"));
    }
}

fn refresh(handle: &tauri::AppHandle) {
    let m = handle.state::<Managed>();
    let queue = m.app.lock().unwrap().queue_handles();
    m.pool.lock().unwrap().reconcile(&queue, &m.app);
    render(handle);
}

fn persist(handle: &tauri::AppHandle) {
    let m = handle.state::<Managed>();
    let d = m.app.lock().unwrap().data.clone();
    save_data(&m.data_file, &d);
}

async fn run_reader(app_handle: tauri::AppHandle, host: String, generation: u64) {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match TikTokLive::builder(&host).connect().await {
            Ok(mut stream) => {
                {
                    let m = app_handle.state::<Managed>(); let mut s = m.app.lock().unwrap();
                    if s.generation != generation {
                        return;
                    }
                    s.status = "live".into();
                    s.error.clear();
                }
                println!("[live] Terhubung ke live @{host} (read-only)");
                refresh(&app_handle);
                loop {
                    if app_handle.state::<Managed>().app.lock().unwrap().generation != generation {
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
                            let added = app_handle.state::<Managed>().app.lock().unwrap().add_comment(&handle, &nickname, &avatar, &msg.comment);
                            if added {
                                { let m=app_handle.state::<Managed>(); let d=m.app.lock().unwrap().data.clone(); save_data(&m.data_file,&d); };
                            }
                            refresh(&app_handle);
                        }
                        Ok(TikTokLiveEvent::LiveEnded(_)) | Ok(TikTokLiveEvent::Disconnected) => {
                            let m = app_handle.state::<Managed>(); let mut s = m.app.lock().unwrap();
                            if s.generation == generation {
                                s.status = "ended".into();
                            }
                            println!("[live] Live berakhir / terputus.");
                            refresh(&app_handle);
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
                    let m = app_handle.state::<Managed>(); let mut s = m.app.lock().unwrap();
                    if s.generation == generation {
                        s.status = "error".into();
                        s.error = format!("@{host} sedang tidak live. Cek link/username host-nya.");
                    }
                    refresh(&app_handle);
                    return;
                }
                if attempts >= 3 {
                    let m = app_handle.state::<Managed>(); let mut s = m.app.lock().unwrap();
                    if s.generation == generation {
                        s.status = "error".into();
                        s.error = format!("Gagal connect ke live @{host}: {msg}");
                    }
                    refresh(&app_handle);
                    return;
                }
                println!("[info] Connect gagal ({msg}), coba lagi 5 detik... ({attempts}/3)");
            }
        }
        if attempts >= 3 {
            let m = app_handle.state::<Managed>(); let mut s = m.app.lock().unwrap();
            if s.generation == generation {
                s.status = "error".into();
                s.error = "Koneksi live terputus berulang kali.".into();
            }
            refresh(&app_handle);
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        if app_handle.state::<Managed>().app.lock().unwrap().generation != generation {
            return;
        }
    }
}

async fn run_mock(app_handle: tauri::AppHandle, generation: u64) {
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
        let m = app_handle.state::<Managed>();
        let mut s = m.app.lock().unwrap();
        s.status = "live".into();
        s.host = "mock".into();
    }
    refresh(&app_handle);
    for (h, n, c) in samples {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if app_handle.state::<Managed>().app.lock().unwrap().generation != generation {
            return;
        }
        println!("[mock-komen] @{h}: {c}");
        { let m=app_handle.state::<Managed>(); m.app.lock().unwrap().add_comment(h, n, "", c); }
        refresh(&app_handle);
    }
}


#[tauri::command]
async fn ipc(handle: tauri::AppHandle, msg: String) {
    let data: serde_json::Value = serde_json::from_str(&msg).unwrap_or_default();
    let cmd = data["cmd"].as_str().unwrap_or("").to_string();
    let m = handle.state::<Managed>();
    match cmd.as_str() {
        "ready" => {}
        "start" => {
            let host = parse_host(data["host"].as_str().unwrap_or(""));
            if host.is_empty() { return; }
            let generation = {
                let mut s = m.app.lock().unwrap();
                s.host = host.clone();
                s.status = "connecting".into();
                s.error.clear();
                s.comments = 0;
                s.generation += 1;
                s.generation
            };
            println!("[bridge] Mulai membaca live @{host}");
            if m.mock {
                tauri::async_runtime::spawn(run_mock(handle.clone(), generation));
            } else {
                tauri::async_runtime::spawn(run_reader(handle.clone(), host, generation));
            }
        }
        "stop" => {
            let mut s = m.app.lock().unwrap();
            s.generation += 1;
            s.status = "idle".into();
        }
        "done" | "skip" => {
            let target = data["handle"].as_str().map(|h| h.to_string())
                .or_else(|| m.app.lock().unwrap().queue_handles().into_iter().next());
            if let Some(target) = target {
                if cmd == "done" { note_pending_check(&handle, &target); }
                if m.app.lock().unwrap().mark(&target, cmd == "done") { persist(&handle); }
                if cmd == "done" { refresh_following(handle.clone(), true); }
            }
        }
        "batchDone" | "batchSkip" => {
            let done = m.app.lock().unwrap().batch_mark(cmd == "batchDone");
            if !done.is_empty() {
                println!("[batch] {} target ditandai", done.len());
                persist(&handle);
            }
        }
        "undo" => { if m.app.lock().unwrap().undo_last() { persist(&handle); } }
        "lanes" => {
            let v = data["value"].as_u64().unwrap_or(4).clamp(1, 6) as usize;
            m.pool.lock().unwrap().lanes = v;
            m.app.lock().unwrap().data.lanes = v;
            persist(&handle);
        }
        "rects" => {
            if let Some(arr) = data["rects"].as_array() {
                m.pool.lock().unwrap().rects = arr.iter().filter_map(|r| {
                    let a = r.as_array()?;
                    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?,
                          a.get(2)?.as_f64()?, a.get(3)?.as_f64()?))
                }).collect();
            }
        }
        "reload" => m.pool.lock().unwrap().reload(&m.app, data["handle"].as_str()),
        "account" => {
            let mut s = m.app.lock().unwrap();
            if let Some(i) = data["index"].as_u64() {
                if (i as usize) < s.data.accounts.len() {
                    s.data.active = i as usize;
                    s.following = None;
                    s.following_baseline = None;
                    s.following_handle.clear();
                    s.last_follow_status.clear();
                    drop(s);
                    persist(&handle);
                    refresh_following(handle.clone(), false);
                }
            }
        }
        "addAccount" => {
            let name = data["name"].as_str().unwrap_or("").trim().to_string();
            if !name.is_empty() {
                {
                    let mut s = m.app.lock().unwrap();
                    s.data.accounts.push(Account::new(&name));
                    s.data.active = s.data.accounts.len() - 1;
                }
                persist(&handle);
            }
        }
        "limit" => {
            m.app.lock().unwrap().acc().limit = data["value"].as_u64().unwrap_or(30).clamp(1, 500) as u32;
            persist(&handle);
        }
        "pace" => {
            m.app.lock().unwrap().acc().pace = data["value"].as_u64().unwrap_or(20).min(600) as u32;
            persist(&handle);
        }
        "nextTemplate" => {
            let mut s = m.app.lock().unwrap();
            s.data.tpl = (s.data.tpl + 1) % TEMPLATES.len();
            drop(s);
            persist(&handle);
        }
        "snapshot" => {
            let parse_list = |key: &str| -> Vec<String> {
                data[key].as_str().unwrap_or("").to_lowercase()
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                    .filter(|x| x.len() >= 2)
                    .map(|x| x.trim_start_matches('@').to_string())
                    .collect::<HashSet<_>>().into_iter().collect()
            };
            {
                let mut s = m.app.lock().unwrap();
                let following = parse_list("following");
                let followers = parse_list("followers");
                if !following.is_empty() { s.data.following_snapshot = following.clone(); }
                if !followers.is_empty() { s.data.followers_snapshot = followers.clone(); }
                s.data.snapshot_date = today_string();
                {
                    let acc = s.acc();
                    acc.prev_notfb = Some(acc.notfb().len());
                    if !following.is_empty() { acc.following_snap = following; }
                    if !followers.is_empty() { acc.followers_snap = followers; }
                    acc.snapshot_date = today_string();
                }
                // Tandai followback lokal dari snapshot followers.
                let set: HashSet<String> = s.data.followers_snapshot.iter().cloned().collect();
                for t in s.acc().targets.iter_mut() {
                    if t.status == "follow" && set.contains(&t.handle.to_lowercase()) {
                        t.status = "followback".into();
                    }
                }
            }
            persist(&handle);
        }
        "openProfile" => {
            // Buka profil dari tracker di tile buat unfollow manual.
            if let Some(h) = data["handle"].as_str() {
                let h = parse_host(h);
                if !h.is_empty() {
                    let mut s = m.app.lock().unwrap();
                    s.suppress_already.insert(h.to_lowercase());
                    let acc = s.acc();
                    if let Some(t) = acc.targets.iter_mut()
                        .find(|t| t.handle.eq_ignore_ascii_case(&h)) {
                        t.status = "antri".into();
                    } else {
                        acc.targets.insert(0, Target {
                            handle: h.clone(), nickname: String::new(),
                            avatar: String::new(), comment: "tracker".into(),
                            status: "antri".into(), followed_on: String::new(),
                        });
                    }
                    // Pindahkan ke depan antrean.
                    let acc = s.acc();
                    if let Some(pos) = acc.targets.iter()
                        .position(|t| t.handle.eq_ignore_ascii_case(&h)) {
                        let t = acc.targets.remove(pos);
                        let front = acc.targets.iter().position(|t| t.status == "antri")
                            .unwrap_or(acc.targets.len());
                        acc.targets.insert(front, t);
                    }
                    drop(s);
                    persist(&handle);
                }
            }
        }

        "addTrackerAccount" => {
            let username = parse_host(data["username"].as_str().unwrap_or(""));
            if !username.is_empty() {
                let mut s = m.app.lock().unwrap();
                if !s.data.accounts.iter().any(|a| a.username.eq_ignore_ascii_case(&username)) {
                    s.data.accounts.push(Account::new(&username));
                    s.data.active = s.data.accounts.len() - 1;
                }
                drop(s);
                persist(&handle);
                refresh_all_counts(handle.clone());
            }
        }
        "deleteAccount" => {
            if let Some(i) = data["index"].as_u64() {
                let mut s = m.app.lock().unwrap();
                if s.data.accounts.len() > 1 && (i as usize) < s.data.accounts.len() {
                    s.data.accounts.remove(i as usize);
                    s.data.active = s.data.active.min(s.data.accounts.len() - 1);
                }
                drop(s);
                persist(&handle);
            }
        }
        "trackerOpen" => {
            // Buka webview login akun tertentu (lazy, folder per akun).
            // handle opsional: profil orang buat unfollow manual;
            // kosong = profil sendiri buat login/ambil daftar.
            let index = data["index"].as_u64().unwrap_or(0) as usize;
            let target = data["handle"].as_str().map(parse_host).unwrap_or_default();
            let (account_id, username) = {
                let mut s = m.app.lock().unwrap();
                if index >= s.data.accounts.len() { return; }
                s.data.active = index;
                let acc = &s.data.accounts[index];
                (acc.id.clone(), acc.username.clone())
            };
            persist(&handle);
            let rect = data["rect"].as_array().and_then(|a| {
                Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?,
                      a.get(2)?.as_f64()?, a.get(3)?.as_f64()?))
            }).unwrap_or((0.0, 0.0, 600.0, 500.0));
            let url_str = if target.is_empty() {
                format!("https://www.tiktok.com/@{username}")
            } else {
                format!("https://www.tiktok.com/@{target}")
            };
            let mut view_guard = m.tracker_view.lock().unwrap();
            let mut acc_guard = m.tracker_account.lock().unwrap();
            if *acc_guard != Some(index) {
                if let Some(old) = view_guard.take() { let _ = old.close(); }
                *acc_guard = None;
            }
            match &*view_guard {
                Some(view) => {
                    if let Ok(url) = url_str.parse() { let _ = view.navigate(url); }
                    let _ = view.set_position(tauri::LogicalPosition::new(rect.0, rect.1));
                    let _ = view.set_size(tauri::LogicalSize::new(rect.2, rect.3));
                    let _ = view.set_zoom(0.8);
                    let _ = view.show();
                }
                None => {
                    let dir = m.webview_dir.parent().unwrap_or(&m.webview_dir)
                        .join("accounts").join(&account_id);
                    let _ = std::fs::create_dir_all(&dir);
                    println!("[tracker] webview akun @{username} dibuka (lazy, folder per akun)");
                    let nav_handle = handle.clone();
                    let builder = tauri::webview::WebviewBuilder::new(
                        "tracker",
                        tauri::WebviewUrl::External(url_str.parse().unwrap()))
                        .data_directory(dir)
                        .initialization_script(format!("{FOLLOW_WATCH_JS}\n{LOGIN_FIT_JS}"))
                        .on_navigation(move |url| {
                            let u = url.to_string();
                            if let Some(rest) = u.strip_prefix("https://megafollow.invalid/list/") {
                                // Daftar following/followers dari halaman sendiri.
                                if let Some((kind, handles)) = rest.split_once('/') {
                                    let list: Vec<String> = handles.split(',')
                                        .map(|h| parse_host(h)).filter(|h| !h.is_empty()).collect();
                                    println!("[tracker] daftar {kind}: {} akun terbaca", list.len());
                                    let m = nav_handle.state::<Managed>();
                                    {
                                        let mut s = m.app.lock().unwrap();
                                        let acc = s.acc();
                                        acc.prev_notfb = Some(acc.notfb().len());
                                        if kind == "following" { acc.following_snap = list; }
                                        else if kind == "followers" { acc.followers_snap = list; }
                                        acc.snapshot_date = today_string();
                                    }
                                    persist(&nav_handle);
                                    refresh(&nav_handle);
                                }
                                return false;
                            }
                            if let Some((kind, h)) = parse_follow_signal(&u) {
                                if kind == "unfollowed" {
                                    note_pending_check(&nav_handle, &h);
                                    let m = nav_handle.state::<Managed>();
                                    {
                                        let mut s = m.app.lock().unwrap();
                                        let acc = s.acc();
                                        acc.following_snap.retain(|x| !x.eq_ignore_ascii_case(&h));
                                        if let Some(t) = acc.targets.iter_mut()
                                            .find(|t| t.handle.eq_ignore_ascii_case(&h)) {
                                            t.status = "skip".into();
                                            t.followed_on.clear();
                                        }
                                    }
                                    persist(&nav_handle);
                                    refresh_following(nav_handle.clone(), true);
                                    refresh_all_counts(nav_handle.clone());
                                }
                                return false;
                            }
                            true
                        });
                    match m.window.add_child(builder,
                        tauri::LogicalPosition::new(rect.0, rect.1),
                        tauri::LogicalSize::new(rect.2, rect.3)) {
                        Ok(view) => { let _ = view.set_zoom(0.8); *view_guard = Some(view); *acc_guard = Some(index); }
                        Err(e) => eprintln!("[error] webview tracker: {e}"),
                    }
                }
            }
        }
        "trackerRect" => {
            if let (Some(view), Some(a)) = (&*m.tracker_view.lock().unwrap(), data["rect"].as_array()) {
                if a.len() == 4 {
                    let (x, y, w, h) = (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0),
                                        a[2].as_f64().unwrap_or(0.0), a[3].as_f64().unwrap_or(0.0));
                    if w > 50.0 && h > 50.0 {
                        let _ = view.set_position(tauri::LogicalPosition::new(x, y));
                        let _ = view.set_size(tauri::LogicalSize::new(w, h));
                        let _ = view.set_zoom(0.8);
                    let _ = view.show();
                    }
                }
            }
        }
        "trackerClose" => {
            if let Some(view) = m.tracker_view.lock().unwrap().take() {
                let _ = view.close();
                println!("[tracker] webview ditutup, dibebaskan");
            }
            *m.tracker_account.lock().unwrap() = None;
        }
        "trackerGrab" => {
            // Baca daftar following/followers yang sedang tampil di
            // halaman profil sendiri: scroll modal + kumpulkan handle,
            // kirim lewat sinyal navigasi. Read-only, tanpa cookie.
            let kind = data["kind"].as_str().unwrap_or("following").to_string();
            if let Some(view) = &*m.tracker_view.lock().unwrap() {
                let js = format!(r#"
(function(){{
 var seen={{}}, out=[];
 function collect(){{
   document.querySelectorAll('a[href^="/@"]').forEach(function(a){{
     var m=a.getAttribute('href').match(/^\/@([A-Za-z0-9._]+)/);
     if(m&&!seen[m[1].toLowerCase()]){{seen[m[1].toLowerCase()]=1;out.push(m[1].toLowerCase());}}
   }});
 }}
 var n=0;
 var iv=setInterval(function(){{
   collect();
   var sc=document.querySelector('[data-e2e="followers-list"],[data-e2e="following-list"]')
     ||document.querySelector('div[class*="DivUserListContainer"],div[class*="user-list"]');
   if(sc) sc.scrollTop=sc.scrollHeight;
   else window.scrollTo(0,document.body.scrollHeight);
   if(++n>=25){{clearInterval(iv);collect();
     location.href='https://megafollow.invalid/list/{kind}/'+out.slice(0,500).join(',');}}
 }},600);
}})();
"#);
                let _ = view.eval(js);
            }
        }
        "refreshCounts" => refresh_all_counts(handle.clone()),
        "clearLog" => {
            m.app.lock().unwrap().data.follow_log.clear();
            persist(&handle);
        }
        "match" => {
            let text = data["text"].as_str().unwrap_or("").to_lowercase();
            let set: HashSet<String> = text
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                .filter(|s| s.len() >= 2)
                .map(|s| s.trim_start_matches('@').to_string())
                .collect();
            {
                let mut s = m.app.lock().unwrap();
                for t in s.acc().targets.iter_mut() {
                    if t.status == "follow" && set.contains(&t.handle.to_lowercase()) {
                        t.status = "followback".into();
                    }
                }
            }
            persist(&handle);
        }
        "chatOpen" => {
            let host = parse_host(data["host"].as_str().unwrap_or(""));
            if !host.is_empty() {
                let rect = data["rect"].as_array().and_then(|a| {
                    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?,
                          a.get(2)?.as_f64()?, a.get(3)?.as_f64()?))
                }).unwrap_or((0.0, 0.0, 400.0, 300.0));
                let mut chat = m.chat.lock().unwrap();
                let mut chat_host = m.chat_host.lock().unwrap();
                match &*chat {
                    Some(view) => {
                        if *chat_host != host {
                            if let Ok(url) = format!("https://www.tiktok.com/@{host}/live").parse() {
                                let _ = view.navigate(url);
                            }
                            *chat_host = host;
                        }
                        let _ = view.set_position(tauri::LogicalPosition::new(rect.0, rect.1));
                        let _ = view.set_size(tauri::LogicalSize::new(rect.2, rect.3));
                        let _ = view.set_zoom(0.8);
                    let _ = view.show();
                    }
                    None => {
                        println!("[chat] panel dibuka, memuat live @{host} (lazy)");
                        let builder = tauri::webview::WebviewBuilder::new(
                            "livechat",
                            tauri::WebviewUrl::External(
                                format!("https://www.tiktok.com/@{host}/live").parse().unwrap()))
                            .data_directory(m.webview_dir.clone())
                            .initialization_script(LOGIN_FIT_JS);
                        match m.window.add_child(builder,
                            tauri::LogicalPosition::new(rect.0, rect.1),
                            tauri::LogicalSize::new(rect.2, rect.3)) {
                            Ok(view) => { let _ = view.set_zoom(0.8); *chat = Some(view); *chat_host = host; }
                            Err(e) => eprintln!("[error] panel chat: {e}"),
                        }
                    }
                }
            }
        }
        "chatRect" => {
            if let (Some(view), Some(a)) = (&*m.chat.lock().unwrap(), data["rect"].as_array()) {
                if a.len() == 4 {
                    let (x, y, w, h) = (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0),
                                        a[2].as_f64().unwrap_or(0.0), a[3].as_f64().unwrap_or(0.0));
                    if w > 50.0 && h > 50.0 {
                        let _ = view.set_position(tauri::LogicalPosition::new(x, y));
                        let _ = view.set_size(tauri::LogicalSize::new(w, h));
                        let _ = view.set_zoom(0.8);
                    let _ = view.show();
                    }
                }
            }
        }
        "chatClose" => {
            // Hancurkan webview-nya, bukan cuma disembunyikan,
            // supaya tidak makan RAM/CPU di background.
            if let Some(view) = m.chat.lock().unwrap().take() {
                let _ = view.close();
                println!("[chat] panel ditutup, webview dibebaskan");
            }
            m.chat_host.lock().unwrap().clear();
        }
        _ => {}
    }
    refresh(&handle);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mock = std::env::args().any(|a| a == "--mock");
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ipc])
        .setup(move |app| {
            // Folder data tetap berdasarkan identifier aplikasi:
            // Windows %APPDATA%\com.moga.megafollow — tidak disentuh
            // installer/update, jadi login + dedupe awet.
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let data_file = data_dir.join("mega-follow-data.json");
            migrate_old_data(&data_file);
            let data = load_data(&data_file);
            let lanes = data.lanes.clamp(1, 6);
            let webview_dir = data_dir.join("webview");
            std::fs::create_dir_all(&webview_dir)?;

            let window = tauri::window::WindowBuilder::new(app, "main")
                .title("Mega Follow")
                .inner_size(1340.0, 900.0)
                .min_inner_size(1020.0, 640.0)
                .build()?;
            app.manage(Managed {
                app: Mutex::new(App {
                    data, status: "idle".into(), host: String::new(),
                    comments: 0, error: String::new(), generation: 0,
                    ready: HashSet::new(), last_action: Vec::new(), following: None, following_baseline: None, following_handle: String::new(), last_follow_status: String::new(), pending_check: None, suppress_already: HashSet::new(),
                }),
                pool: Mutex::new(Pool { slots: Vec::new(), lanes, rects: Vec::new() }),
                data_file,
                mock,
                window: window.clone(),
                webview_dir: webview_dir.clone(),
                chat: Mutex::new(None),
                chat_host: Mutex::new(String::new()),
                tracker_view: Mutex::new(None),
                tracker_account: Mutex::new(None),
            });
            let size = window.inner_size()?;
            let main_builder = tauri::webview::WebviewBuilder::new(
                "main", tauri::WebviewUrl::App("index.html".into()))
                .data_directory(webview_dir.clone())
                .auto_resize();
            window.add_child(main_builder, tauri::LogicalPosition::new(0.0, 0.0), size)?;

            // Enam slot tile: 4 lane grid + 2 preload, semua berbagi
            // data_directory yang sama = satu sesi login TikTok.
            let handle = app.handle().clone();
            let mut slots = Vec::new();
            for idx in 0..6 {
                let load_handle = handle.clone();
                let newwin_handle = handle.clone();
                let builder = tauri::webview::WebviewBuilder::new(
                    format!("tile{idx}"),
                    tauri::WebviewUrl::External("about:blank".parse().unwrap()))
                    .data_directory(webview_dir.clone())
                    .initialization_script(format!("{FOLLOW_WATCH_JS}\n{LOGIN_FIT_JS}"))
                    .on_navigation({
                        let nav_handle = handle.clone();
                        move |url| {
                            if let Some((kind, h)) = parse_follow_signal(&url.to_string()) {
                                let m = nav_handle.state::<Managed>();
                                if kind == "already"
                                    && m.app.lock().unwrap().suppress_already.contains(&h.to_lowercase()) {
                                    return false; // dibuka dari tracker, biarkan user unfollow manual
                                }
                                println!("[follow] sinyal {kind} @{h} -> tile lanjut otomatis");
                                if kind == "followed" { note_pending_check(&nav_handle, &h); }
                                if kind == "unfollowed" {
                                    note_pending_check(&nav_handle, &h);
                                    let mut s = m.app.lock().unwrap();
                                    s.suppress_already.remove(&h.to_lowercase());
                                    if let Some(t) = s.acc().targets.iter_mut()
                                        .find(|t| t.handle.eq_ignore_ascii_case(&h)) {
                                        t.status = "skip".into();
                                        t.followed_on.clear();
                                    }
                                    s.data.following_snapshot.retain(|x| !x.eq_ignore_ascii_case(&h));
                                    drop(s);
                                    persist(&nav_handle);
                                    refresh_following(nav_handle.clone(), true);
                                } else if m.app.lock().unwrap().mark(&h, true) {
                                    persist(&nav_handle);
                                }
                                if kind == "followed" { refresh_following(nav_handle.clone(), true); }
                                refresh(&nav_handle);
                                return false; // cegat navigasi penanda
                            }
                            true
                        }
                    })
                    .on_page_load(move |_webview, payload| {
                        if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                            let m = load_handle.state::<Managed>();
                            let slot_handle = m.pool.lock().unwrap().slots.get(idx)
                                .and_then(|s| s.handle.clone());
                            if let Some(h) = slot_handle {
                                if payload.url().to_string().to_lowercase()
                                    .contains(&format!("/@{}", h.to_lowercase())) {
                                    println!("[tile] @{h} siap (slot {idx})");
                                    m.app.lock().unwrap().ready.insert(h.to_lowercase());
                                    render(&load_handle);
                                }
                            }
                        }
                    })
                    .on_new_window(move |url, _features| {
                        if let Some(view) = newwin_handle.get_webview(&format!("tile{idx}")) {
                            let _ = view.navigate(url);
                        }
                        tauri::webview::NewWindowResponse::Deny
                    });
                match window.add_child(builder, tauri::LogicalPosition::new(0.0, 0.0),
                                       tauri::LogicalSize::new(10.0, 10.0)) {
                    Ok(view) => {
                        let _ = view.hide();
                        slots.push(Slot { view, handle: None, shown: None });
                    }
                    Err(e) => eprintln!("[error] tile slot {idx}: {e}"),
                }
            }
            {
                let m = handle.state::<Managed>();
                m.pool.lock().unwrap().slots = slots;
                let queue = m.app.lock().unwrap().queue_handles();
                if queue.is_empty() {
                    let pool = m.pool.lock().unwrap();
                    if let Some(slot) = pool.slots.first() {
                        println!("[tile] warm-up cache TikTok di background");
                        if let Ok(url) = "https://www.tiktok.com/".parse() {
                            let _ = slot.view.navigate(url);
                        }
                    }
                }
            }
            refresh(&handle);
            refresh_following(handle.clone(), false);
            refresh_all_counts(handle.clone());
            // Refresh berkala ringan tiap 90 detik.
            let periodic = handle.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(90));
                refresh_following(periodic.clone(), false);
            });

            let close_handle = handle.clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                    persist(&close_handle);
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Mega Follow");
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
            last_action: Vec::new(), following: None, following_baseline: None, following_handle: String::new(), last_follow_status: String::new(), pending_check: None, suppress_already: HashSet::new(),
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
            last_action: Vec::new(), following: None, following_baseline: None, following_handle: String::new(), last_follow_status: String::new(), pending_check: None, suppress_already: HashSet::new(),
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
            last_action: Vec::new(), following: None, following_baseline: None, following_handle: String::new(), last_follow_status: String::new(), pending_check: None, suppress_already: HashSet::new(),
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
            ready: HashSet::new(), last_action: Vec::new(), following: None, following_baseline: None, following_handle: String::new(), last_follow_status: String::new(), pending_check: None, suppress_already: HashSet::new(),
        };
        app.data.lanes = 4; // batch diuji di mode 4 tile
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
    fn parse_follow_signal_variants() {
        assert_eq!(parse_follow_signal("https://megafollow.invalid/followed/andi.aff"),
                   Some(("followed", "andi.aff".to_string())));
        assert_eq!(parse_follow_signal("https://megafollow.invalid/already/budi"),
                   Some(("already", "budi".to_string())));
        assert_eq!(parse_follow_signal("https://www.tiktok.com/@andi"), None);
        assert_eq!(parse_follow_signal("https://megafollow.invalid/followed/"), None);
        assert_eq!(parse_follow_signal("https://megafollow.invalid/klik/andi"), None);
    }

    #[test]
    fn following_count_dan_own_handle() {
        assert_eq!(parse_following_count(r#"{"stats":{"followingCount":135,"followerCount":61}}"#), Some(135));
        assert_eq!(parse_following_count(r#"{"followingCount":"","x":1}"#), None);
        assert_eq!(parse_following_count("tidak ada"), None);
        assert_eq!(own_handle("Tyan @tyan0432"), "tyan0432");
        assert_eq!(own_handle("SemenitTau"), "SemenitTau");
    }

    #[test]
    fn tracker_belum_followback() {
        let mut app = App {
            data: Data::default(), status: "live".into(), host: "mock".into(),
            comments: 0, error: String::new(), generation: 1,
            ready: HashSet::new(), last_action: Vec::new(), following: None, following_baseline: None, following_handle: String::new(), last_follow_status: String::new(), pending_check: None, suppress_already: HashSet::new(),
        };
        app.data.following_snapshot = vec!["andi".into(), "budi".into(), "citra".into()];
        app.data.followers_snapshot = vec!["budi".into()];
        assert!(app.add_comment("andi", "Andi", "", "fb"));
        app.acc().targets[0].status = "follow".into();
        app.acc().targets[0].followed_on = "2026-12-10".into();
        let list = tracker_list(&app.data, &app.data.accounts[0]);
        let handles: Vec<&str> = list.iter().map(|v| v["handle"].as_str().unwrap()).collect();
        assert_eq!(handles, vec!["andi", "citra"], "budi followback, andi terlama dulu");
        assert_eq!(list[0]["since"], "2026-12-10");
    }

    #[test]
    fn parse_host_variants() {
        assert_eq!(parse_host("https://www.tiktok.com/@namahost/live"), "namahost");
        assert_eq!(parse_host("@namahost"), "namahost");
        assert_eq!(parse_host("namahost"), "namahost");
    }
}
