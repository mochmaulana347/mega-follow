# Mega Follow

Satu app buat follow-back manual **batch**, bukan bot. Metode lama
(buka profil satu-satu, tunggu loading, balik, ulangi) diganti grid tile.

## Cara pakai

1. Install **Mega Follow** dari installer NSIS, buka aplikasinya, tempel link live / username host **sekali**,
   klik **Mulai baca live**.
2. Yang komen `fb / 999 / 9999 / done / follback / followback / amanah`
   masuk antrean sendiri. Yang sudah pernah masuk / sudah difollow /
   sudah diskip **tidak masuk lagi**, tersimpan lokal antar sesi.
3. **4 profil TikTok tampil sekaligus satu layar** (grid 2x2), 2 target
   berikutnya di-preload tersembunyi. Antrean visual di kiri: hijau =
   sedang di tile, biru = preload, titik hijau = profil siap.
4. Tap **Follow asli** di tiap tile. Pertama kali login TikTok web di
   tile 1 (sekali saja, sesi dipakai bersama semua tile), lalu klik
   **Muat ulang tile**.
5. Beres satu batch → tekan **Space** (atau tombol Batch beres): 4 tile
   langsung refill, 2 dari preload tanpa loading, sisanya memuat sambil
   kamu tap tile yang sudah siap. Atau per tile: **✓ Sudah** / tombol
   **1-4**, **Shift+1-4** = skip, lane itu saja yang refill.
   Salah tandai? **Urungkan** (Ctrl+Z). **R** = muat ulang tile.
6. PC terasa berat? Ganti **Tile 2 ringan** (2 tampil + 2 preload).
   Counter hari ini/batas + timer jeda di kiri atas. Statistik,
   cocokkan followback, salin komen variasi ada di sidebar.

## Batasan jujur

- App hanya **membaca** komentar live publik, tanpa login untuk membacanya.
- **Tidak ada** follow/komen/like otomatis, tidak ada klik otomatis,
  tidak ada injeksi script ke TikTok, tidak ada cookie harvesting.
  Tombol Follow yang kamu tap adalah tombol asli TikTok di tile;
  app tidak bisa mendeteksi tap itu, makanya konfirmasi ✓/Space manual.
- 6 halaman TikTok bersamaan (4 tile + 2 preload) lebih berat dari
  1 profil: pakai mode 2 tile kalau laptop lag. Shortcut hanya jalan
  saat fokus di panel app (klik header tile/sidebar dulu setelah tap
  Follow di dalam tile).
- Kalau login TikTok web di tile bermasalah (captcha/blank), fallback:
  buka profil yang sama di browser biasa, tap Follow di sana, balik
  tandai ✓ di tile-nya.
- Login + data tersimpan tetap di `%APPDATA%\com.moga.megafollow`
  (Tauri v2, identifier `com.moga.megafollow`). Update/reinstall
  tidak menghapus folder itu, jadi tidak login ulang tiap update.
  Data versi lama di samping exe dimigrasi otomatis sekali.
- Protokol live TikTok tidak resmi (crate piratetok-live-rs); bisa
  berubah sewaktu-waktu. Batas follow harian di app adalah batas
  buatanmu sendiri, bukan jaminan aman dari restriksi TikTok — tetap
  pelan dan wajar, jeda antar batch.

## Build

- Installer Windows (NSIS per-user) dibuat GitHub Actions
  (`.github/workflows/build-windows.yml`).
- Build sendiri: `npm install && npx tauri build --bundles nsis`.
- Tes flow tanpa live asli: jalankan exe dengan `--mock`.
