# Mega Follow

Satu app simple buat follow-back manual. Bukan bot.

## Cara pakai (sesimple ini)

1. Buka **mega-follow.exe**.
2. Tempel link live atau ketik username host **sekali**, klik **Mulai**.
3. Yang komen `fb / 999 / 9999 / done / follback / followback / amanah`
   masuk antrean sendiri. Yang sudah pernah masuk / sudah difollow /
   sudah diskip **tidak masuk lagi**, tersimpan lokal antar sesi dan antar live.
4. Layar utama cuma satu kartu target: foto, nama, @username, komennya.
   Klik **Buka & Follow** → profil terbuka di jendela TikTok tertanam →
   login TikTok web di situ (sekali saja) → tap **Follow** manual.
5. Balik ke app, tekan **Space** = Sudah + target berikutnya. **Skip** buat lewati.
6. Counter hari ini/batas dan timer jeda ada di atas. Ganti akun pencatatan
   lewat dropdown kecil. Statistik + cocokkan followback di tab kedua.
7. Tombol **Salin komen berikutnya** buat komen bervariasi, kirim manual.

## Batasan jujur

- App hanya **membaca** komentar live publik, tanpa login untuk membacanya.
- **Tidak ada** follow/komen/like otomatis, tidak ada klik otomatis,
  tidak ada injeksi script ke TikTok, tidak ada cookie harvesting.
  Sesi login TikTok web di jendela profil milikmu sendiri di app lokal.
- Kalau login TikTok web di webview bermasalah (captcha/blank), fallback:
  buka profil yang sama di browser biasa, tap Follow di sana, balik tekan Space.
- Data tersimpan di `mega-follow-data.json` di folder yang sama dengan exe.
  Jangan hapus file itu kalau tidak mau antrean/dedupe mulai dari nol.
- Protokol live TikTok tidak resmi (crate piratetok-live-rs); bisa berubah
  sewaktu-waktu. Batas follow harian di app adalah batas buatanmu sendiri,
  bukan jaminan aman dari restriksi TikTok — tetap pelan dan wajar.

## Build

- Binary Windows dibuat GitHub Actions (`.github/workflows/build-windows.yml`).
- Build sendiri di Windows: pasang Rust dari rustup.rs, jalankan `build.bat`.
- Tes flow tanpa live asli: `mega-follow.exe --mock`.
