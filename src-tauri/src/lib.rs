//! Mega Unfollow — Tauri v2, versi final simpel multi-akun.
//!
//! Satu alur saja: pilih akun -> Ambil daftar -> tap tombol
//! Following/Unfollow ASLI di tile profil TikTok (manual, tangan
//! user) -> aplikasi mendeteksi tombol berubah, lalu pindah sendiri
//! ke orang berikutnya yang tidak follback.
//!
//! Batas keras: aplikasi TIDAK PERNAH mengklik Follow/Unfollow/chat,
//! tidak auto-chat, tidak mengambil cookie/token, tidak mengakali
//! CAPTCHA/batasan TikTok. Yang otomatis hanya membaca daftar
//! Following/Followers dari halaman akun user sendiri (scroll+read),
//! menyusun antrean, mendeteksi hasil tap user, dan navigasi tile.
//! Klik navigasi yang dilakukan script hanya membuka daftar
//! Following/Followers di profil sendiri saat "Ambil daftar".
//!
//! Login persisten per akun: identifier aplikasi tetap
//! com.moga.megafollow, jadi folder data lama
//! (%APPDATA%\com.moga.megafollow\accounts\<username>) dan data
//! mega-follow-data.json versi Mega Follow tetap dipakai —
//! user tidak login ulang setelah update ke Mega Unfollow.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

/// Jeda antar unfollow (detik) supaya ritme tetap wajar dan
/// tidak memancing CAPTCHA. Ditampilkan sebagai countdown jelas.
const PACE_SECS: u64 = 15;
const DEFAULT_DAILY_LIMIT: u32 = 10;

fn default_daily_limit() -> u32 { DEFAULT_DAILY_LIMIT }

/// Target lama dari Mega Follow, dipertahankan hanya sebagai
/// sumber tanggal follow (masa tenggang 1 hari).
#[derive(Clone, Serialize, Deserialize, Default)]
struct Target {
    handle: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    followed_on: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    #[serde(default)]
    name: String,
    #[serde(default)]
    username: String,
    /// Id folder profil webview per akun (login persisten).
    #[serde(default)]
    id: String,
    #[serde(default)]
    following_snap: Vec<String>,
    #[serde(default)]
    followers_snap: Vec<String>,
    #[serde(default)]
    snapshot_date: String,
    /// Daftar "Pertahankan": tidak pernah masuk antrean lagi.
    #[serde(default)]
    keep: Vec<String>,
    #[serde(default = "default_daily_limit")]
    daily_limit: u32,
    #[serde(default)]
    unfollow_date: String,
    #[serde(default)]
    unfollow_today: u32,
    #[serde(default)]
    targets: Vec<Target>,
}

impl Account {
    fn new(username: &str) -> Self {
        let username = parse_host(username);
        Account {
            name: username.clone(),
            id: username.to_lowercase(),
            username,
            following_snap: Vec::new(),
            followers_snap: Vec::new(),
            snapshot_date: String::new(),
            keep: Vec::new(),
            daily_limit: DEFAULT_DAILY_LIMIT,
            unfollow_date: String::new(),
            unfollow_today: 0,
            targets: Vec::new(),
        }
    }
    fn today_count(&self) -> u32 {
        if self.unfollow_date == today_string() { self.unfollow_today } else { 0 }
    }
    fn limit_reached(&self) -> bool {
        self.today_count() >= self.daily_limit.max(1)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Data {
    #[serde(default)]
    active: usize,
    #[serde(default)]
    accounts: Vec<Account>,
}

impl Default for Data {
    fn default() -> Self {
        Data {
            active: 0,
            accounts: vec![Account::new("semenitau"), Account::new("lilache07")],
        }
    }
}

/// Antrean unfollow: Following − Followers − keep − skip sesi ini.
/// Masa tenggang 1 hari: yang diketahui baru difollow hari ini
/// (tanggal follow lokal = hari ini) tidak masuk. Yang tanggalnya
/// diketahui diurutkan terlama dulu; yang tidak diketahui diambil
/// dari urutan bawah daftar Following (paling lama) lebih dulu.
fn build_queue(acc: &Account, skipped: &HashSet<String>, today: &str) -> Vec<String> {
    let followers: HashSet<String> = acc.followers_snap.iter()
        .map(|h| h.to_lowercase()).collect();
    let keep: HashSet<String> = acc.keep.iter()
        .map(|h| h.to_lowercase()).collect();
    let mut dates: HashMap<String, String> = HashMap::new();
    for t in &acc.targets {
        if (t.status == "follow" || t.status == "followback") && !t.followed_on.is_empty() {
            dates.insert(t.handle.to_lowercase(), t.followed_on.clone());
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut known: Vec<(String, String)> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for h in &acc.following_snap {
        let low = h.to_lowercase();
        if !seen.insert(low.clone()) { continue; }
        if low == acc.username.to_lowercase() { continue; }
        if followers.contains(&low) || keep.contains(&low) || skipped.contains(&low) {
            continue;
        }
        match dates.get(&low) {
            Some(d) if d.as_str() >= today => continue, // baru difollow <1 hari
            Some(d) => known.push((h.clone(), d.clone())),
            None => unknown.push(h.clone()),
        }
    }
    known.sort_by(|a, b| a.1.cmp(&b.1)
        .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    unknown.reverse(); // bawah daftar Following = paling lama
    known.into_iter().map(|(h, _)| h).chain(unknown).collect()
}

struct App {
    data: Data,
    /// "" | login | grab | queue | done
    purpose: String,
    grab_stage: String, // following | followers
    message: String,
    session_done: u32,
    skipped: HashSet<String>,
    pace_until_ms: u64,
    waiting_pace: bool,
}

impl App {
    fn acc(&mut self) -> &mut Account {
        let i = self.data.active.min(self.data.accounts.len() - 1);
        &mut self.data.accounts[i]
    }
    fn acc_ref(&self) -> &Account {
        &self.data.accounts[self.data.active.min(self.data.accounts.len() - 1)]
    }
    fn queue(&self) -> Vec<String> {
        build_queue(self.acc_ref(), &self.skipped, &today_string())
    }
    fn view(&self) -> serde_json::Value {
        let acc = self.acc_ref();
        let queue = self.queue();
        serde_json::json!({
            "accounts": self.data.accounts.iter().enumerate().map(|(i, a)| serde_json::json!({
                "index": i,
                "username": a.username,
                "active": i == self.data.active,
                "followingSnap": a.following_snap.len(),
                "followersSnap": a.followers_snap.len(),
                "snapshotDate": a.snapshot_date,
                "todayCount": a.today_count(),
                "dailyLimit": a.daily_limit,
            })).collect::<Vec<_>>(),
            "active": self.data.active,
            "activeUsername": acc.username,
            "purpose": self.purpose,
            "grabStage": self.grab_stage,
            "message": self.message,
            "queueCount": queue.len(),
            "queuePreview": queue.iter().take(10).cloned().collect::<Vec<_>>(),
            "current": queue.first().cloned(),
            "sessionDone": self.session_done,
            "todayCount": acc.today_count(),
            "dailyLimit": acc.daily_limit,
            "limitReached": acc.limit_reached(),
            "keepCount": acc.keep.len(),
            "paceSecs": PACE_SECS,
            "paceUntilMs": self.pace_until_ms,
            "waitingPace": self.waiting_pace,
            "snapshotDate": acc.snapshot_date,
            "followingSnap": acc.following_snap.len(),
            "followersSnap": acc.followers_snap.len(),
        })
    }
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

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn parse_host(input: &str) -> String {
    let s = input.trim();
    if let Some(pos) = s.find("tiktok.com/@") {
        let rest = &s[pos + "tiktok.com/@".len()..];
        return rest.chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
            .collect();
    }
    s.trim_start_matches('@')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect()
}

/// Username akun sendiri dari nama lama ("Tyan @tyan0432" -> tyan0432).
fn own_handle(account_name: &str) -> String {
    if let Some(pos) = account_name.find('@') {
        return parse_host(&account_name[pos..]);
    }
    parse_host(account_name)
}

fn load_data(path: &PathBuf) -> Data {
    let mut data: Data = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    for acc in &mut data.accounts {
        if acc.username.is_empty() { acc.username = own_handle(&acc.name); }
        if acc.id.is_empty() { acc.id = acc.username.to_lowercase(); }
        if acc.daily_limit == 0 { acc.daily_limit = DEFAULT_DAILY_LIMIT; }
    }
    // Buang akun lama yang username-nya kosong/duplikat hasil migrasi.
    let mut seen = HashSet::new();
    data.accounts.retain(|a| !a.username.is_empty()
        && seen.insert(a.username.to_lowercase()));
    if data.accounts.is_empty() {
        data.accounts = Data::default().accounts;
    }
    data.active = data.active.min(data.accounts.len() - 1);
    data
}

fn save_data(path: &PathBuf, data: &Data) {
    if let Ok(s) = serde_json::to_string_pretty(data) {
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let _ = std::fs::write(path, s);
    }
}

/// Migrasi data versi lama di samping exe, sekali saja.
fn migrate_old_data(new_path: &PathBuf) {
    if new_path.exists() { return; }
    let mut candidates = vec![PathBuf::from("mega-follow-data.json")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("mega-follow-data.json"));
        }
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

/// Script observasi di tile profil. TIDAK pernah mengklik apa pun:
/// hanya mendengar klik asli user (isTrusted) pada tombol
/// Following/Teman, memberi garis penanda visual di tombol itu,
/// dan mengamati tombol berubah jadi Follow/Ikuti setelah tap user
/// (termasuk setelah user menekan konfirmasi Unfollow dari TikTok),
/// lalu memberi sinyal ke Rust lewat navigasi domain penanda yang
/// dicegat on_navigation. Profil yang ternyata sudah tidak
/// difollow disinyalkan "notfollowing" supaya antrean lanjut.
const UNFOLLOW_WATCH_JS: &str = r#"
(function(){
 if(window.__muWatch) return; window.__muWatch=1;
 var FOLLOW=['follow','follow back','ikuti','ikuti balik'];
 var DONE=['following','friends','mengikuti','teman'];
 var born=Date.now();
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
 var sentFor=null, clickedDoneFor=null;
 function signal(kind,h){
   if(!h||sentFor===h+kind)return; sentFor=h+kind;
   location.href='https://megafollow.invalid/'+kind+'/'+encodeURIComponent(h);
 }
 function check(){
   var h=handle(); if(!h)return;
   var b=btn(), st=state(); if(!b||!st)return;
   if(st==='done'){
     b.style.outline='3px solid #25d0a5'; b.style.outlineOffset='2px';
   } else {
     b.style.outline=''; b.style.outlineOffset='';
   }
   if(st==='follow'&&clickedDoneFor===h) signal('unfollowed',h);
   else if(st==='follow'&&clickedDoneFor!==h&&Date.now()-born>3000
           &&location.pathname.indexOf('/live')<0) signal('notfollowing',h);
 }
 document.addEventListener('click',function(e){
   if(!e.isTrusted)return;
   var h=handle(); if(!h)return;
   var b=btn(); if(!b)return;
   if(b.contains(e.target)&&state()==='done') clickedDoneFor=h;
 },true);
 new MutationObserver(function(){check()}).observe(document.documentElement,{subtree:true,childList:true,characterData:true});
 setInterval(check,700);
 check();
})();
"#;

/// Halaman login TikTok (modal QR) lebih tinggi dari panel:
/// paksa modal bisa scroll dan tidak melebihi tinggi webview,
/// supaya barcode QR utuh terlihat. Hanya CSS, tanpa klik apa pun.
const LOGIN_FIT_JS: &str = r#"
(function(){
 if(window.__muFit) return; window.__muFit=1;
 var st=document.createElement('style');
 st.textContent='html,body{overflow-y:auto!important}'
  +'[class*="DivModal"],[class*="ModalContainer"],[class*="LoginContainer"],[class*="DivLogin"]'
  +'{max-height:98vh!important;overflow-y:auto!important}';
 (document.head||document.documentElement).appendChild(st);
})();
"#;

/// Baca daftar Following/Followers dari modal di profil sendiri:
/// scroll + kumpulkan handle, kirim lewat sinyal navigasi.
/// Mode auto: klik angka Following/Followers (navigasi daftar saja,
/// BUKAN tombol follow) untuk membuka modalnya. Mode manual: user
/// sudah membuka modalnya sendiri, script hanya membaca.
/// Read-only, tanpa cookie/token.
fn grab_js(kind: &str, auto_open: bool) -> String {
    format!(r#"
(function(){{
 var kind='{kind}', autoOpen={auto_open};
 function signal(path){{ location.href='https://megafollow.invalid/'+path; }}
 function container(){{
   return document.querySelector('[data-e2e="following-list"],[data-e2e="followers-list"]')
     || document.querySelector('div[class*="DivUserListContainer"]')
     || document.querySelector('[role="dialog"]');
 }}
 function collectFrom(sc, seen, out){{
   sc.querySelectorAll('a[href^="/@"]').forEach(function(a){{
     var m=a.getAttribute('href').match(/^\/@([A-Za-z0-9._]+)/);
     if(m&&!seen[m[1].toLowerCase()]){{seen[m[1].toLowerCase()]=1;out.push(m[1].toLowerCase());}}
   }});
 }}
 function readList(){{
   var sc=container();
   if(!sc){{ signal('listfail/'+kind); return; }}
   var seen={{}}, out=[], n=0, lastCount=-1, stable=0;
   var iv=setInterval(function(){{
     collectFrom(sc,seen,out);
     sc.scrollTop=sc.scrollHeight;
     var inner=sc.querySelector('div');
     if(inner) inner.scrollTop=inner.scrollHeight;
     if(out.length===lastCount) stable++; else {{stable=0;lastCount=out.length;}}
     n++;
     if(n>=40||stable>=6){{clearInterval(iv);collectFrom(sc,seen,out);
       if(out.length===0) signal('listfail/'+kind);
       else signal('list/'+kind+'/'+out.slice(0,800).join(','));}}
   }},600);
 }}
 if(!autoOpen){{ readList(); return; }}
 // Buka modal daftar: tab di modal yang sudah terbuka, atau
 // angka Following/Followers di profil sendiri.
 var labels=kind==='following'?['following','mengikuti']:['followers','pengikut'];
 var dlg=document.querySelector('[role="dialog"]');
 if(dlg){{
   var els=dlg.querySelectorAll('button,div,span');
   for(var i=0;i<els.length;i++){{
     var t=(els[i].textContent||'').trim().toLowerCase();
     if(labels.indexOf(t)>=0){{ els[i].click(); setTimeout(readList,1600); return; }}
   }}
 }}
 var stat=document.querySelector('[data-e2e="'+kind+'-count"]')
   ||document.querySelector('[data-e2e="'+kind+'"]');
 if(stat){{
   var el=stat;
   for(var j=0;j<4&&el;j++){{ el.click(); el=el.parentElement; }}
   setTimeout(readList,2000);
 }} else {{
   signal('listfail/'+kind);
 }}
}})();
"#)
}

/// Parse sinyal observasi: (jenis, handle).
fn parse_signal(url: &str) -> Option<(&str, String)> {
    let rest = url.strip_prefix("https://megafollow.invalid/")?;
    let (kind, handle) = rest.split_once('/')?;
    if kind != "unfollowed" && kind != "notfollowing" { return None; }
    let handle: String = handle.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect();
    if handle.is_empty() { None } else { Some((kind, handle)) }
}

struct Managed {
    app: Mutex<App>,
    data_file: PathBuf,
    window: tauri::window::Window,
    data_dir: PathBuf,
    /// Satu webview panel saja (login / ambil daftar / tile antrean),
    /// lazy, folder profil per akun. Ganti akun = dihancurkan.
    panel: Mutex<Option<tauri::Webview>>,
    panel_account: Mutex<Option<usize>>,
    panel_rect: Mutex<(f64, f64, f64, f64)>,
}

fn render(handle: &tauri::AppHandle) {
    let m = handle.state::<Managed>();
    let view = m.app.lock().unwrap().view();
    if let Some(main) = handle.get_webview("main") {
        let _ = main.eval(format!("window.render({view})"));
    }
}

fn persist(handle: &tauri::AppHandle) {
    let m = handle.state::<Managed>();
    let d = m.app.lock().unwrap().data.clone();
    save_data(&m.data_file, &d);
}

fn navigate_panel(handle: &tauri::AppHandle, url_str: &str) {
    let m = handle.state::<Managed>();
    let guard = m.panel.lock().unwrap();
    if let Some(view) = &*guard {
        if let Ok(url) = url_str.parse() {
            let _ = view.navigate(url);
        }
        let _ = view.set_zoom(0.8);
        let _ = view.show();
    }
}

fn close_panel(handle: &tauri::AppHandle) {
    let m = handle.state::<Managed>();
    if let Some(view) = m.panel.lock().unwrap().take() {
        let _ = view.close();
    }
    *m.panel_account.lock().unwrap() = None;
}

/// Buka panel webview akun aktif ke url tertentu, di rect dari UI.
/// Login tersimpan di folder per akun, panel full-height dari UI,
/// zoom 80%, modal QR bisa scroll (LOGIN_FIT_JS).
fn open_panel(handle: &tauri::AppHandle, url_str: &str) {
    let m = handle.state::<Managed>();
    let (index, account_id, username) = {
        let s = m.app.lock().unwrap();
        let i = s.data.active.min(s.data.accounts.len() - 1);
        let acc = &s.data.accounts[i];
        (i, acc.id.clone(), acc.username.clone())
    };
    let rect = *m.panel_rect.lock().unwrap();
    let mut panel_guard = m.panel.lock().unwrap();
    let mut acc_guard = m.panel_account.lock().unwrap();
    if *acc_guard != Some(index) {
        if let Some(old) = panel_guard.take() { let _ = old.close(); }
        *acc_guard = None;
    }
    match &*panel_guard {
        Some(view) => {
            if let Ok(url) = url_str.parse() { let _ = view.navigate(url); }
            let _ = view.set_position(tauri::LogicalPosition::new(rect.0, rect.1));
            let _ = view.set_size(tauri::LogicalSize::new(rect.2, rect.3));
            let _ = view.set_zoom(0.8);
            let _ = view.show();
        }
        None => {
            let dir = m.data_dir.join("accounts").join(&account_id);
            let _ = std::fs::create_dir_all(&dir);
            println!("[panel] webview akun @{username} dibuka (folder per akun)");
            let nav_handle = handle.clone();
            let newwin_handle = handle.clone();
            let builder = tauri::webview::WebviewBuilder::new(
                "panel",
                tauri::WebviewUrl::External(
                    url_str.parse().unwrap_or_else(|_| "https://www.tiktok.com/".parse().unwrap())))
                .data_directory(dir)
                .initialization_script(format!("{UNFOLLOW_WATCH_JS}\n{LOGIN_FIT_JS}"))
                .on_navigation(move |url| {
                    let u = url.to_string();
                    if let Some(rest) = u.strip_prefix("https://megafollow.invalid/list/") {
                        if let Some((kind, handles)) = rest.split_once('/') {
                            let list: Vec<String> = handles.split(',')
                                .map(parse_host).filter(|h| !h.is_empty()).collect();
                            on_list_read(&nav_handle, kind, list);
                        }
                        return false;
                    }
                    if let Some(rest) = u.strip_prefix("https://megafollow.invalid/listfail/") {
                        on_list_fail(&nav_handle, rest);
                        return false;
                    }
                    if let Some((kind, h)) = parse_signal(&u) {
                        on_unfollow_signal(&nav_handle, kind, &h);
                        return false;
                    }
                    true
                })
                .on_new_window(move |url, _features| {
                    if let Some(view) = newwin_handle.get_webview("panel") {
                        let _ = view.navigate(url);
                    }
                    tauri::webview::NewWindowResponse::Deny
                });
            match m.window.add_child(builder,
                tauri::LogicalPosition::new(rect.0, rect.1),
                tauri::LogicalSize::new(rect.2, rect.3)) {
                Ok(view) => {
                    let _ = view.set_zoom(0.8);
                    *panel_guard = Some(view);
                    *acc_guard = Some(index);
                }
                Err(e) => eprintln!("[error] webview panel: {e}"),
            }
        }
    }
}

/// Daftar Following/Followers selesai dibaca dari halaman sendiri.
fn on_list_read(handle: &tauri::AppHandle, kind: &str, list: Vec<String>) {
    println!("[daftar] {kind}: {} akun terbaca", list.len());
    let next_stage;
    {
        let m = handle.state::<Managed>();
        let mut s = m.app.lock().unwrap();
        if list.is_empty() {
            s.message = format!(
                "Daftar {kind} kosong/gagal dibaca. Pastikan sudah login, \
                 buka daftarnya manual di profil, lalu tombol Baca {}.",
                if kind == "following" { "Following" } else { "Followers" });
            drop(s);
            render(handle);
            return;
        }
        {
            let acc = s.acc();
            if kind == "following" { acc.following_snap = list; }
            else { acc.followers_snap = list; }
            acc.snapshot_date = today_string();
        }
        if kind == "following" && s.purpose == "grab" {
            s.grab_stage = "followers".into();
            s.message = "Daftar Following terbaca. Lanjut membaca Followers…".into();
            next_stage = Some("followers");
        } else {
            next_stage = None;
        }
    }
    persist(handle);
    if let Some(stage) = next_stage {
        render(handle);
        let h = handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            eval_panel(&h, &grab_js(stage, true));
        });
        return;
    }
    // Dua daftar beres: langsung masuk antrean unfollow.
    start_queue(handle);
}

fn on_list_fail(handle: &tauri::AppHandle, kind: &str) {
    let m = handle.state::<Managed>();
    let mut s = m.app.lock().unwrap();
    s.message = format!(
        "Daftar {} belum bisa dibuka otomatis. Kalau belum login, login dulu di panel ini. \
         Kalau sudah, tap angka {} di profilmu sampai daftarnya terbuka, \
         lalu pencet tombol Baca {} di atas panel.",
        if kind == "following" { "Following" } else { "Followers" },
        if kind == "following" { "Following" } else { "Followers" },
        if kind == "following" { "Following" } else { "Followers" });
    drop(s);
    render(handle);
}

fn eval_panel(handle: &tauri::AppHandle, js: &str) {
    let m = handle.state::<Managed>();
    let guard = m.panel.lock().unwrap();
    if let Some(view) = &*guard {
        let _ = view.eval(js);
    }
}

/// Masuk mode antrean: buka profil orang pertama yang tidak follback.
fn start_queue(handle: &tauri::AppHandle) {
    let (current, limit_reached, queue_len) = {
        let m = handle.state::<Managed>();
        let mut s = m.app.lock().unwrap();
        let q = s.queue();
        let limit = s.acc_ref().limit_reached();
        s.purpose = "queue".into();
        s.waiting_pace = false;
        s.pace_until_ms = 0;
        if limit {
            s.message = format!(
                "Batas harian tercapai ({} unfollow hari ini). \
                 Istirahat dulu, lanjut besok biar tidak kena CAPTCHA.",
                s.acc_ref().today_count());
        } else if q.is_empty() {
            s.message = "Antrean kosong — tidak ada yang tidak follback \
                         (atau semua masuk daftar Pertahankan / baru difollow hari ini).".into();
        } else {
            s.message = format!(
                "Antrean {} orang tidak follback, dari yang paling lama. \
                 Tap tombol Following (bergaris hijau) di profil ini buat unfollow.",
                q.len());
        }
        (q.first().cloned(), limit, q.len())
    };
    render(handle);
    if limit_reached || queue_len == 0 {
        return;
    }
    if let Some(target) = current {
        open_panel(handle, &format!("https://www.tiktok.com/@{target}"));
    }
}

/// Sinyal hasil tap user di tile antrean.
fn on_unfollow_signal(handle: &tauri::AppHandle, kind: &str, target: &str) {
    let m = handle.state::<Managed>();
    let mut advance = false;
    let mut pace = false;
    {
        let mut s = m.app.lock().unwrap();
        if s.purpose != "queue" || s.waiting_pace { return; }
        let current = s.queue().first().cloned();
        if current.as_deref().map(|c| !c.eq_ignore_ascii_case(target)).unwrap_or(true) {
            return;
        }
        if kind == "unfollowed" {
            let today = today_string();
            {
                let acc = s.acc();
                acc.following_snap.retain(|x| !x.eq_ignore_ascii_case(target));
                if acc.unfollow_date != today {
                    acc.unfollow_date = today;
                    acc.unfollow_today = 0;
                }
                acc.unfollow_today += 1;
            }
            s.session_done += 1;
            advance = true;
            pace = true;
            println!("[unfollow] @{target} ter-unfollow (tap manual user)");
        } else if kind == "notfollowing" {
            // Daftar basi: ternyata sudah tidak difollow, lewati saja.
            s.acc().following_snap.retain(|x| !x.eq_ignore_ascii_case(target));
            s.message = format!("@{target} ternyata sudah tidak kamu follow, lanjut berikutnya.");
            advance = true;
        }
    }
    if !advance { return; }
    persist(handle);
    if pace {
        // Jeda wajar antar unfollow, countdown jelas di UI.
        let (limit_reached, queue_len) = {
            let mut s = m.app.lock().unwrap();
            let limit = s.acc_ref().limit_reached();
            let qlen = s.queue().len();
            if limit {
                s.purpose = "done".into();
                s.message = format!(
                    "Batas harian tercapai ({} unfollow hari ini). Berhenti dulu, lanjut besok.",
                    s.acc_ref().today_count());
            } else if qlen == 0 {
                s.purpose = "done".into();
                s.message = "Antrean habis. Semua yang tidak follback sudah dibereskan.".into();
            } else {
                s.waiting_pace = true;
                s.pace_until_ms = now_ms() + PACE_SECS * 1000;
                s.message = format!(
                    "✓ @{target} ter-unfollow. Jeda {PACE_SECS} detik biar ritmenya wajar, \
                     lalu lanjut sendiri ke berikutnya.");
            }
            (limit, qlen)
        };
        render(handle);
        if limit_reached || queue_len == 0 {
            close_panel(handle);
            render(handle);
            return;
        }
        let h = handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(PACE_SECS));
            let m = h.state::<Managed>();
            let next = {
                let mut s = m.app.lock().unwrap();
                if s.purpose != "queue" || !s.waiting_pace { return; }
                s.waiting_pace = false;
                s.pace_until_ms = 0;
                let q = s.queue();
                s.message = format!(
                    "Sisa antrean {} orang. Tap tombol Following (bergaris hijau) buat unfollow.",
                    q.len());
                q.first().cloned()
            };
            render(&h);
            if let Some(target) = next {
                navigate_panel(&h, &format!("https://www.tiktok.com/@{target}"));
            }
        });
    } else {
        render(handle);
        let next = m.app.lock().unwrap().queue().first().cloned();
        if let Some(target) = next {
            navigate_panel(handle, &format!("https://www.tiktok.com/@{target}"));
        }
    }
}

#[tauri::command]
async fn ipc(handle: tauri::AppHandle, msg: String) {
    let data: serde_json::Value = serde_json::from_str(&msg).unwrap_or_default();
    let cmd = data["cmd"].as_str().unwrap_or("").to_string();
    let m = handle.state::<Managed>();
    if let Some(a) = data["rect"].as_array() {
        if a.len() == 4 {
            *m.panel_rect.lock().unwrap() = (
                a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0),
                a[2].as_f64().unwrap_or(600.0), a[3].as_f64().unwrap_or(600.0));
        }
    }
    match cmd.as_str() {
        "ready" => {}
        "rect" => {
            let rect = *m.panel_rect.lock().unwrap();
            if let Some(view) = &*m.panel.lock().unwrap() {
                if rect.2 > 50.0 && rect.3 > 50.0 {
                    let _ = view.set_position(tauri::LogicalPosition::new(rect.0, rect.1));
                    let _ = view.set_size(tauri::LogicalSize::new(rect.2, rect.3));
                    let _ = view.set_zoom(0.8);
                    let _ = view.show();
                }
            }
        }
        "selectAccount" => {
            if let Some(i) = data["index"].as_u64() {
                let changed = {
                    let mut s = m.app.lock().unwrap();
                    if (i as usize) < s.data.accounts.len() && s.data.active != i as usize {
                        s.data.active = i as usize;
                        s.purpose = String::new();
                        s.skipped.clear();
                        s.session_done = 0;
                        s.waiting_pace = false;
                        s.pace_until_ms = 0;
                        s.message = String::new();
                        true
                    } else { false }
                };
                if changed {
                    close_panel(&handle);
                    persist(&handle);
                }
            }
        }
        "addAccount" => {
            let username = parse_host(data["username"].as_str().unwrap_or(""));
            if !username.is_empty() {
                let mut s = m.app.lock().unwrap();
                if let Some(pos) = s.data.accounts.iter()
                    .position(|a| a.username.eq_ignore_ascii_case(&username)) {
                    s.data.active = pos;
                } else {
                    s.data.accounts.push(Account::new(&username));
                    s.data.active = s.data.accounts.len() - 1;
                }
                s.purpose = String::new();
                s.skipped.clear();
                s.session_done = 0;
                drop(s);
                close_panel(&handle);
                persist(&handle);
            }
        }
        "deleteAccount" => {
            if let Some(i) = data["index"].as_u64() {
                let mut s = m.app.lock().unwrap();
                if s.data.accounts.len() > 1 && (i as usize) < s.data.accounts.len() {
                    s.data.accounts.remove(i as usize);
                    s.data.active = s.data.active.min(s.data.accounts.len() - 1);
                    s.purpose = String::new();
                    s.skipped.clear();
                    s.session_done = 0;
                }
                drop(s);
                close_panel(&handle);
                persist(&handle);
            }
        }
        "setLimit" => {
            let v = data["value"].as_u64().unwrap_or(DEFAULT_DAILY_LIMIT as u64)
                .clamp(1, 100) as u32;
            m.app.lock().unwrap().acc().daily_limit = v;
            persist(&handle);
        }
        "openLogin" => {
            let username = {
                let mut s = m.app.lock().unwrap();
                s.purpose = "login".into();
                s.message = "Login TikTok di panel ini sekali saja, tersimpan per akun. \
                             Habis login, pencet Ambil daftar.".into();
                s.acc_ref().username.clone()
            };
            render(&handle);
            open_panel(&handle, &format!("https://www.tiktok.com/@{username}"));
        }
        "grab" => {
            let username = {
                let mut s = m.app.lock().unwrap();
                s.purpose = "grab".into();
                s.grab_stage = "following".into();
                s.skipped.clear();
                s.message = "Membaca daftar Following lalu Followers dari profilmu… \
                             jangan tutup panelnya.".into();
                s.acc_ref().username.clone()
            };
            render(&handle);
            open_panel(&handle, &format!("https://www.tiktok.com/@{username}"));
            let h = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                let still = {
                    let m = h.state::<Managed>();
                    let s = m.app.lock().unwrap();
                    s.purpose == "grab" && s.grab_stage == "following"
                };
                if still {
                    eval_panel(&h, &grab_js("following", true));
                }
            });
        }
        "grabManual" => {
            let kind = data["kind"].as_str().unwrap_or("following").to_string();
            {
                let mut s = m.app.lock().unwrap();
                s.purpose = "grab".into();
                s.grab_stage = kind.clone();
                s.message = format!(
                    "Membaca daftar {} yang sedang terbuka…",
                    if kind == "following" { "Following" } else { "Followers" });
            }
            render(&handle);
            eval_panel(&handle, &grab_js(&kind, false));
        }
        "startQueue" => start_queue(&handle),
        "skip" => {
            let next = {
                let mut s = m.app.lock().unwrap();
                if s.purpose == "queue" && !s.waiting_pace {
                    if let Some(current) = s.queue().first().cloned() {
                        s.skipped.insert(current.to_lowercase());
                        s.message = format!("@{current} dilewati sesi ini.");
                    }
                }
                s.queue().first().cloned()
            };
            render(&handle);
            match next {
                Some(target) => navigate_panel(&handle,
                    &format!("https://www.tiktok.com/@{target}")),
                None => {
                    m.app.lock().unwrap().purpose = "done".into();
                    close_panel(&handle);
                    render(&handle);
                }
            }
        }
        "keep" => {
            let next = {
                let mut s = m.app.lock().unwrap();
                if s.purpose == "queue" && !s.waiting_pace {
                    if let Some(current) = s.queue().first().cloned() {
                        let acc = s.acc();
                        if !acc.keep.iter().any(|k| k.eq_ignore_ascii_case(&current)) {
                            acc.keep.push(current.clone());
                        }
                        s.message = format!(
                            "@{current} masuk daftar Pertahankan, tidak akan muncul lagi.");
                    }
                }
                s.queue().first().cloned()
            };
            persist(&handle);
            render(&handle);
            match next {
                Some(target) => navigate_panel(&handle,
                    &format!("https://www.tiktok.com/@{target}")),
                None => {
                    m.app.lock().unwrap().purpose = "done".into();
                    close_panel(&handle);
                    render(&handle);
                }
            }
        }
        "closePanel" => {
            {
                let mut s = m.app.lock().unwrap();
                s.purpose = String::new();
                s.waiting_pace = false;
                s.pace_until_ms = 0;
            }
            close_panel(&handle);
        }
        _ => {}
    }
    render(&handle);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ipc])
        .setup(move |app| {
            // Identifier tetap com.moga.megafollow: folder data lama
            // Mega Follow (login per akun + data) tetap dipakai.
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let data_file = data_dir.join("mega-follow-data.json");
            migrate_old_data(&data_file);
            let data = load_data(&data_file);
            let webview_dir = data_dir.join("webview");
            std::fs::create_dir_all(&webview_dir)?;

            let window = tauri::window::WindowBuilder::new(app, "main")
                .title("Mega Unfollow")
                .inner_size(1280.0, 860.0)
                .min_inner_size(980.0, 620.0)
                .build()?;
            app.manage(Managed {
                app: Mutex::new(App {
                    data,
                    purpose: String::new(),
                    grab_stage: String::new(),
                    message: String::new(),
                    session_done: 0,
                    skipped: HashSet::new(),
                    pace_until_ms: 0,
                    waiting_pace: false,
                }),
                data_file,
                window: window.clone(),
                data_dir: data_dir.clone(),
                panel: Mutex::new(None),
                panel_account: Mutex::new(None),
                panel_rect: Mutex::new((360.0, 60.0, 860.0, 760.0)),
            });
            let size = window.inner_size()?;
            let main_builder = tauri::webview::WebviewBuilder::new(
                "main", tauri::WebviewUrl::App("index.html".into()))
                .data_directory(webview_dir)
                .auto_resize();
            window.add_child(main_builder, tauri::LogicalPosition::new(0.0, 0.0), size)?;

            let close_handle = app.handle().clone();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                    persist(&close_handle);
                }
            });
            render(app.handle());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Mega Unfollow");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc_with(following: &[&str], followers: &[&str]) -> Account {
        let mut acc = Account::new("semenitau");
        acc.following_snap = following.iter().map(|s| s.to_string()).collect();
        acc.followers_snap = followers.iter().map(|s| s.to_string()).collect();
        acc
    }

    #[test]
    fn antrean_tidak_follback_terlama_dulu() {
        // Daftar Following urutan tampil: terbaru di atas.
        let acc = acc_with(
            &["baru", "tengah", "lama", "follback"],
            &["follback"],
        );
        let q = build_queue(&acc, &HashSet::new(), "2026-12-18");
        assert_eq!(q, vec!["lama", "tengah", "baru"],
            "follback keluar, sisanya dari bawah daftar (paling lama)");
    }

    #[test]
    fn tenggang_sehari_dan_keep_dan_skip() {
        let mut acc = acc_with(&["kemarin", "hariini", "dijaga", "dilewati"], &[]);
        acc.targets = vec![
            Target { handle: "kemarin".into(), status: "follow".into(),
                     followed_on: "2026-12-17".into() },
            Target { handle: "hariini".into(), status: "follow".into(),
                     followed_on: "2026-12-18".into() },
        ];
        acc.keep = vec!["dijaga".into()];
        let mut skipped = HashSet::new();
        skipped.insert("dilewati".to_string());
        let q = build_queue(&acc, &skipped, "2026-12-18");
        assert_eq!(q, vec!["kemarin"],
            "baru difollow hari ini belum masuk, keep/skip tidak muncul");
    }

    #[test]
    fn tanggal_diketahui_urut_terlama() {
        let mut acc = acc_with(&["b", "a", "tanpa-tanggal"], &[]);
        acc.targets = vec![
            Target { handle: "a".into(), status: "follow".into(),
                     followed_on: "2026-12-10".into() },
            Target { handle: "b".into(), status: "follow".into(),
                     followed_on: "2026-12-12".into() },
        ];
        let q = build_queue(&acc, &HashSet::new(), "2026-12-18");
        assert_eq!(q, vec!["a", "b", "tanpa-tanggal"]);
    }

    #[test]
    fn batas_harian_dan_reset() {
        let mut acc = Account::new("lilache07");
        acc.daily_limit = 10;
        acc.unfollow_date = today_string();
        acc.unfollow_today = 10;
        assert!(acc.limit_reached());
        acc.unfollow_date = "2026-12-17".into();
        assert_eq!(acc.today_count(), 0, "ganti hari hitungan reset");
        assert!(!acc.limit_reached());
    }

    #[test]
    fn parse_sinyal_dan_username() {
        assert_eq!(parse_signal("https://megafollow.invalid/unfollowed/andi.aff"),
                   Some(("unfollowed", "andi.aff".to_string())));
        assert_eq!(parse_signal("https://megafollow.invalid/notfollowing/budi"),
                   Some(("notfollowing", "budi".to_string())));
        assert_eq!(parse_signal("https://www.tiktok.com/@andi"), None);
        assert_eq!(parse_signal("https://megafollow.invalid/klik/andi"), None);
        assert_eq!(parse_host("https://www.tiktok.com/@semenitau/live"), "semenitau");
        assert_eq!(parse_host("@lilache07"), "lilache07");
        assert_eq!(own_handle("Tyan @tyan0432"), "tyan0432");
    }

    #[test]
    fn migrasi_data_lama_tetap_terbaca() {
        // Bentuk data Mega Follow v2.3.1 (field ekstra diabaikan).
        let old = r#"{"active":1,"tpl":0,"lanes":1,"accounts":[
            {"name":"SemenitTau","limit":30,"pace":20,"targets":[],
             "id":"semenitau","username":"semenitau",
             "following_snap":["andi"],"followers_snap":[],
             "snapshot_date":"2026-12-16"},
            {"name":"lilache07","limit":30,"pace":20,"targets":[],
             "id":"lilache07","username":"lilache07",
             "following_snap":[],"followers_snap":[]}
        ]}"#;
        let data: Data = serde_json::from_str(old).unwrap();
        assert_eq!(data.accounts.len(), 2);
        assert_eq!(data.accounts[0].following_snap, vec!["andi"]);
        assert_eq!(data.accounts[0].daily_limit, DEFAULT_DAILY_LIMIT);
        assert_eq!(data.accounts[1].id, "lilache07",
            "folder login lama per akun dipertahankan");
    }
}
