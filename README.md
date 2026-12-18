# Mega Unfollow

Versi final simpel dari Mega Follow: **cuma unfollow yang tidak
follback**, multi-akun, satu alur. Fitur live/chat/log lama sudah
dibuang semua.

Klik Unfollow tetap **tanganmu sendiri** di tombol asli TikTok.
Aplikasi yang mengurus sisanya: membaca daftar, menyusun antrean,
mendeteksi tombol berubah setelah tap-mu, lalu pindah sendiri ke
orang berikutnya. Tidak ada tombol "selesai".

## Cara pakai

1. Install **Mega Unfollow** dari installer NSIS. Kalau sebelumnya
   pakai Mega Follow, install saja di atasnya: login per akun dan
   data lama tetap dipakai, tidak login ulang.
2. Pilih akun di kiri (`@semenitau`, `@lilache07`, atau tambah
   username sendiri). Tiap akun loginnya tersimpan sendiri-sendiri.
3. Pencet **Ambil daftar**. Aplikasi membuka profilmu, membaca
   daftar Following lalu Followers, dan menyusun antrean yang tidak
   follback dari yang paling lama. Yang baru kamu follow hari ini
   belum masuk antrean (masa tenggang sehari).
   - Belum login? Login dulu di panel yang terbuka (QR utuh, panel
     full-height, zoom 80%), lalu pencet **Ambil daftar** lagi.
   - Daftarnya tidak terbuka sendiri? Tap angka Following/Followers
     di profilmu sampai daftarnya tampil, lalu pencet tombol
     **Baca Following** / **Baca Followers** di atas panel.
4. Profil orang pertama muncul. **Tap tombol Following bergaris
   hijau** buat unfollow, tekan konfirmasi TikTok kalau muncul.
   Aplikasi mendeteksi tombol berubah, menghitungnya, jeda 15 detik
   (countdown tampil), lalu lanjut sendiri ke berikutnya.
5. **Skip** = lewati orang ini sesi ini saja. **Pertahankan** =
   masuk daftar keep akun itu, tidak akan muncul lagi.
6. Batas default 10 unfollow per hari per akun (bisa diubah di kiri
   bawah). Batas tercapai = aplikasi berhenti sendiri dengan pesan
   jelas. Ini batas buatanmu, bukan jaminan bebas CAPTCHA — tetap
   pelan dan wajar.

## Batas keras

- Aplikasi **tidak pernah** mengklik Follow/Unfollow/chat sendiri.
  Script di tile hanya *mendengar* klik aslimu (`isTrusted`),
  memberi garis hijau di tombol Following, dan mengamati tombol
  berubah setelah tap-mu.
- Satu-satunya klik navigasi dari script adalah membuka daftar
  Following/Followers di profilmu sendiri saat **Ambil daftar**
  (klik angka Following/Followers, bukan tombol follow).
- Tidak ada auto-chat, tidak ada pengambilan cookie/token, tidak
  ada cara mengakali CAPTCHA/batasan TikTok. Muncul CAPTCHA?
  Selesaikan sendiri di panel, atau berhenti hari itu.
- Login + data tersimpan di `%APPDATA%\com.moga.megafollow`
  (identifier sengaja tetap sama seperti Mega Follow), folder
  login per akun di `accounts\<username>`. Update/reinstall tidak
  menghapus folder itu.
- Daftar Following/Followers dibaca dari halaman web TikTok akunmu
  sendiri (scroll + baca handle yang tampil). Kalau TikTok mengubah
  tampilan webnya, pembacaan bisa gagal — tombol Baca manual di
  atas panel adalah cadangannya.

## Struktur folder

```text
mega-follow-app/
  dist/
    index.html            UI satu layar (sidebar akun + panel tile)
  src-tauri/
    Cargo.toml            nama/versi paket, dependensi Rust
    tauri.conf.json       nama produk, versi, identifier, bundel NSIS
    capabilities/
      default.json        izin webview utama
    icons/                ikon aplikasi
    src/
      main.rs             titik masuk, memanggil lib::run()
      lib.rs              SEMUA logika Rust (lihat peta di bawah)
  .github/workflows/
    build-windows.yml     CI: cargo test + build installer NSIS
  package.json            Tauri CLI buat build lokal
```

## Peta kode (file mana mengatur apa)

Semua logika ada di `src-tauri/src/lib.rs`, UI di `dist/index.html`.
Komunikasi UI <-> Rust lewat satu perintah Tauri `ipc` (JSON):
UI mengirim `{cmd: "..."}`, Rust membalas dengan memanggil
`window.render(state)` di UI.

Di `lib.rs`, cari nama ini:

| Bagian | Fungsi/konstanta | Mengatur |
| --- | --- | --- |
| Antrean unfollow | `build_queue()` | Following − Followers − keep − skip, tenggang 1 hari, urut terlama |
| Batas harian | `Account::today_count()`, `limit_reached()`, `DEFAULT_DAILY_LIMIT` | hitungan per hari per akun, reset ganti hari |
| Jeda antar unfollow | `PACE_SECS`, `on_unfollow_signal()` | countdown 15 detik lalu pindah sendiri |
| Multi-login | `open_panel()`, `close_panel()` | satu webview panel, folder profil `accounts\<username>` per akun |
| Ambil daftar | `grab_js()`, `on_list_read()`, `on_list_fail()` | scroll+baca daftar Following/Followers, fallback manual |
| Deteksi hasil tap | `UNFOLLOW_WATCH_JS`, `parse_signal()`, `on_unfollow_signal()` | dengar klik asli user, tombol berubah = berhasil |
| Modal QR login | `LOGIN_FIT_JS` | modal login bisa scroll, QR tidak kepotong |
| Data/migrasi | `load_data()`, `save_data()`, `migrate_old_data()` | baca data lama Mega Follow, simpan JSON |
| Perintah dari UI | `ipc()` | selectAccount, addAccount, grab, skip, keep, setLimit, dll |
| Tampilan state | `App::view()` | JSON yang dikirim ke `window.render()` |

Di `dist/index.html`: `window.render(s)` menggambar ulang sidebar
akun, antrean, dan bar atas panel dari state Rust. Area
`#panelBody` adalah tempat webview TikTok ditempel Rust persis di
atasnya (rect dikirim UI lewat `sendRect()`), jadi jangan ubah id
itu tanpa mengubah `open_panel()`/`rect` di Rust.

Mau ubah perilaku yang sering ditanya:

- Batas harian default: `DEFAULT_DAILY_LIMIT` di `lib.rs`.
- Jeda antar unfollow: `PACE_SECS` di `lib.rs`.
- Masa tenggang: aturan `d >= today` di `build_queue()`.
- Akun bawaan pertama kali: `Data::default()` di `lib.rs`.
- Warna/font UI: variabel `:root` di atas `dist/index.html`.

## Build sendiri di Windows (T480)

Syarat sekali saja: Rust (rustup), Node.js LTS, dan Microsoft
C++ Build Tools + WebView2 (biasanya sudah ada). Kalau belum ada
Rust/Node, install dari rustup.rs dan nodejs.org dulu.

Buka folder hasil ekstrak source ini di File Explorer, klik kanan
di area kosong folder, pilih buka terminal di folder itu. Lalu
jalankan perintah ini **satu per satu**, tunggu tiap perintah
selesai sebelum lanjut. Baris yang diawali tanda pagar adalah
penjelasan, jangan ikut diketik.

```text
# 1. Install Tauri CLI lokal proyek ini
npm install

# 2. Jalankan tes logika antrean/batas/migrasi
cargo test --manifest-path src-tauri/Cargo.toml

# 3. Build installer Windows (NSIS)
npx tauri build --bundles nsis
```

Installer hasilnya ada di folder ini:

```text
src-tauri\target\release\bundle\nsis\
```

Nama filenya kira-kira `Mega Unfollow_3.0.0_x64-setup.exe`.
Klik dua kali buat install, tidak perlu administrator
(install per-user).

## Jalanin mode dev (tanpa bikin installer)

Di terminal folder proyek yang sama, satu perintah ini membuka
aplikasi versi dev langsung dari source:

```text
npx tauri dev
```

Ubah `dist/index.html` atau `src-tauri/src/lib.rs`, simpan, lalu
tutup dan jalankan lagi perintah di atas buat melihat hasilnya.
Data/login dev tetap memakai folder `%APPDATA%\com.moga.megafollow`
yang sama dengan versi install, jadi hati-hati: akun dan daftar
keep yang kamu ubah di dev adalah data aslimu.

## Tes

```text
cargo test --manifest-path src-tauri/Cargo.toml
```

Tesnya menutup: antrean tidak-follback urut terlama, tenggang
sehari, daftar keep/skip, batas harian + reset, parse sinyal
unfollow, dan migrasi data lama Mega Follow. CI GitHub Actions
(`.github/workflows/build-windows.yml`) menjalankan tes yang sama
lalu build installer NSIS di Windows setiap push ke `main`.
