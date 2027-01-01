<p align="center"><img src="docs/sampul.png" alt="Sekilas: widget ringan langsung di taskbar Windows 11"></p>

<p align="center">
  <a href="https://github.com/NixxyHorwitz/sekilas-taskbar/releases/latest"><img src="https://img.shields.io/github/v/release/NixxyHorwitz/sekilas-taskbar?label=versi&color=1A6DFF" alt="Versi terbaru"></a>
  <a href="https://github.com/NixxyHorwitz/sekilas-taskbar/actions/workflows/ci.yml"><img src="https://github.com/NixxyHorwitz/sekilas-taskbar/actions/workflows/ci.yml/badge.svg" alt="Status tes"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/lisensi-MIT-1A6DFF" alt="Lisensi MIT"></a>
</p>

Sekilas menaruh cuaca, lagu, Pomodoro, to-do, dan pemantau laptop langsung di taskbar asli Windows 11. Semuanya bisa digeser, diubah ukurannya, dan diatur dari satu aplikasi. Ditulis dengan Rust dalam satu file exe, tanpa hak admin.

> **English:** Sekilas ("at a glance") puts lightweight, fully adjustable widgets right inside the Windows 11 taskbar. The interface is in Indonesian.

## Unduh

1. Ambil `sekilas.exe` dari [rilis terbaru](https://github.com/NixxyHorwitz/sekilas-taskbar/releases/latest).
2. Buka filenya, masuk ke **Umum**, lalu klik **Pasang ke Windows**.

Setelah itu Sekilas ada di Start, pencarian Windows, dan Win+R (`sekilas`). Butuh Windows 11 64-bit.

File exe-nya belum ditandatangani, jadi Windows SmartScreen mungkin bertanya saat pertama dibuka. SHA-256 tiap rilis ada di `SHA256SUMS.txt`.

## Yang bisa dilakukan

<p align="center"><img src="docs/popup.png" alt="Menu klik kanan, cuaca, kalender, jadwal salat, lagu, to-do, dan laci"></p>

| Modul | Klik kiri di taskbar |
| --- | --- |
| Laci, sampai tiga | Membuka modul-modul yang disimpan di dalamnya |
| Sistem | Gabungan statistik dengan grafik, tiap inti prosesor, dan aplikasi terberat |
| Cuaca | Hujan tiga jam ke depan, prakiraan per jam dan enam hari |
| Info gempa | Gempa terbaru dari BMKG beserta jaraknya dari kota pilihan |
| Penjaga laptop | Aplikasi terberat saat RAM, prosesor, suhu, atau disk kelewat batas |
| Mikrofon dan kamera | Aplikasi yang sedang atau terakhir memakainya |
| Lagu | Detail, progres, kontrol lengkap, dan lirik berjalan |
| Volume dan mikrofon | Penggeser, volume per aplikasi, dan senyap |
| To-do dan catatan | Daftar yang bisa langsung diisi, dengan pengingat dari kalimat biasa seperti "besok jam 9 kirim laporan" |
| Clipboard | Semua yang pernah disalin, termasuk gambar dan file, untuk dicari dan ditempel lagi |
| Rak file | Tempat singgah untuk file, foto dari web, tautan, dan teks yang diseret |
| Mode Kerja | Rangkuman sesi kerja hari ini dan seminggu, dan tombol mulainya |
| Modul Pintar | Membuka modul yang sedang ditampilkannya |
| Pomodoro | Mulai atau jeda, dengan enam gaya dan bunyi saat berganti fase. Arahkan mouse untuk membuka detailnya |
| CPU, RAM, GPU, suhu GPU, penyimpanan, baterai, internet | Pop-up detail |
| Kipas | Berputar mengikuti RPM asli, dengan pop-up detail |
| Kalender | Kalender sebulan |
| Jadwal salat | Semua waktu hari ini, dengan pengingat |
| Stopwatch | Mulai atau berhenti |
| Tombol cepat | Tangkap layar, kunci laptop, dan tautan pilihan sendiri |
| Jam dunia, hitung mundur | Diatur lewat klik kanan |

- **Menyesuaikan ruang.** Tiap modul punya tampilan Lengkap, Ringkas, dan Mini. Pilihan Otomatis meringkas sendiri saat taskbar penuh.
- **Merapat sendiri.** Ruang kosong antar modul ditutup otomatis, dan bisa dimatikan.
- **Banyak gaya.** Setiap modul punya beberapa bentuk yang bisa dipilih.
- **Geser dan ubah ukuran.** Seret modul ke mana saja di taskbar. Ctrl+gulir mengubah ukurannya dari 70 sampai 125 persen.
- **Gabungkan.** Seret modul ke atas modul lain, tahan sebentar, lalu lepas. Hasilnya laci, atau tampilan sistem yang lebih detail kalau keduanya statistik.
- **Menu klik kanan yang jelas.** Semua pilihan satu modul terlihat sekaligus, dan perubahannya langsung tampil.
- **Clipboard yang ingat.** Salinan disimpan 30 hari, juga setelah laptop dimatikan. `Ctrl+Alt+V` menempel yang terakhir dan `Ctrl+Alt+C` membuka riwayatnya; keduanya bisa diganti. Nyalakan modul Clipboard untuk mulai merekam.
- **Rak file.** Seret apa saja ke modulnya, raknya terbuka sendiri, lalu lempar isinya ke aplikasi lain. Foto dari web tidak perlu diunduh dulu.
- **Mode Kerja.** Merekam sesi kerja, berdiri sendiri atau bersama Pomodoro, lalu merangkumnya: aplikasi yang paling sering dipakai, data naik dan turun, tugas selesai, sampai commit git. Laporan mingguannya bisa disalin sebagai teks.
- **Pomodoro yang jujur.** Kalau kamu pergi, timernya menjeda diri, dan waktu fokus tercatat ke tugas yang dipilih. Aplikasi pengganggu bisa ditahan selama fokus.
- **Modul Pintar.** Satu tempat yang isinya berganti ke yang sedang penting. Cocok untuk taskbar yang sempit.
- **Hemat baterai.** Tanpa charger, animasi berhenti dan pembacaan data melambat.
- **Cuaca yang hidup.** Hujan, angin, awan, petir, dan bintang bergerak di pop-up sesuai cuacanya, dan ikon di taskbar ikut bergerak. Berhenti sendiri saat ada layar penuh atau penghemat baterai menyala.
- **Warna bebas.** Setiap warna di setiap modul bisa diganti, satu per satu atau sekaligus.
- **Cuaca sampai kecamatan.** Cari nama kota atau kecamatan, atau tempel koordinat dari Google Maps.
- **Pembaruan.** Sekilas memberi tahu saat ada versi baru. Tidak ada yang dipasang tanpa persetujuan. Setelah diperbarui, fitur barunya ditandai titik oranye di aplikasi pengaturan.

## Aplikasi pengaturan

| Beranda | Halaman modul |
| --- | --- |
| ![Beranda dengan peta taskbar](docs/beranda.png) | ![Halaman Pomodoro dengan enam gaya](docs/pomodoro.png) |

## Privasi

Sekilas tidak punya akun, iklan, atau pelacakan. Setelan, tugas, dan catatan hanya disimpan di komputer. Yang dihubungi lewat internet hanya:

- **Open-Meteo**, dengan nama kota yang dicari dan koordinat kota pilihan, kalau modul cuaca menyala.
- **OpenStreetMap**, dengan nama tempat yang kamu cari di halaman cuaca.
- **LRCLIB**, dengan judul, penyanyi, album, dan durasi lagu, kalau lirik berjalan dinyalakan. Awalnya mati, dan lagu dari browser punya izin sendiri.
- **BMKG**, untuk mengambil daftar gempa, kalau info gempa menyala. Jaraknya dihitung di komputer, jadi lokasi tidak dikirim.
- **Situs asal gambar**, kalau gambar yang diseret ke rak hanya berupa alamat. Bisa dimatikan di halaman rak file.
- **GitHub**, dua kali sehari untuk memeriksa versi baru. Bisa dimatikan di **Umum > Pembaruan**.

Riwayat clipboard tidak pernah dikirim ke mana pun dan dienkripsi dengan akun Windows pengguna. Salinan yang ditandai rahasia, misalnya dari pengelola kata sandi, tidak direkam.

Mode Kerja hanya merekam selama dinyalakan: nama aplikasi, lama pemakaiannya, jumlah data internet, dan hal serupa. Ketikan, isi layar, dan kata sandi tidak pernah dibaca, dan judul jendela baru dicatat kalau diizinkan. Rekamannya hanya disimpan di komputer dan bisa dihapus kapan saja.

Penanda mikrofon dan kamera hanya membaca catatan pemakaian milik Windows, tanpa pernah membuka mikrofon atau kameranya.

File pembaruan harus cocok dengan SHA-256 yang dicatat GitHub sebelum dijalankan.

## Batasan

- RPM kipas dibaca dari driver ASUS (`\\.\ATKACPI`) dengan perintah baca saja, jadi kecepatan kipas tidak pernah diubah. Di laptop merek lain modul ini kosong.
- Info gempa bukan peringatan dini. Datanya baru ada setelah BMKG menerbitkannya.
- Rak file tidak bisa melempar ke aplikasi yang berjalan sebagai administrator, karena dibatasi Windows, atau ke aplikasi yang memang tidak menerima seretan.
- Data naik dan turun di Mode Kerja dihitung untuk seluruh laptop, bukan per aplikasi.
- Lirik hanya muncul untuk lagu yang tersedia di LRCLIB.
- Widget menempel ke taskbar milik Windows Explorer, jadi pembaruan besar Windows bisa saja mengubah perilakunya.

## File dan perintah

Data ada di sebelah exe, yaitu `%LOCALAPPDATA%\Programs\Sekilas`: `config.toml` untuk setelan, `todo.json` untuk tugas dan catatan, `riwayat.json` untuk menit fokus per hari, folder `clipboard` untuk riwayat salinan, `kerja` untuk rekaman Mode Kerja, dan `rak` untuk isi rak yang berasal dari web.

| Perintah | Yang berjalan |
| --- | --- |
| `sekilas` | Aplikasi pengaturan; menyalakan widget kalau belum berjalan |
| `sekilas --page fan` | Aplikasi pengaturan di halaman satu modul |
| `sekilas --widget` | Hanya widget taskbar |
| `sekilas --install` | Memasang atau memperbarui |
| `sekilas --uninstall` | Mencopot |

## Build sendiri

Pasang [rustup](https://rustup.rs), lalu:

```powershell
rustup set default-host x86_64-pc-windows-gnu
cargo test
cargo build --release
```

Hasilnya di `target/release/sekilas.exe`. Visual Studio tidak diperlukan. Beberapa versi pustaka sengaja dikunci di `Cargo.toml`, karena versi terbarunya butuh alat yang tidak ada di toolchain itu.

<details>
<summary>Susunan kode dan cara menambah modul</summary>

| Bagian | Isi |
| --- | --- |
| `src/widget.rs` | Jendela widget di taskbar, geser, dan pop-up |
| `src/layout.rs`, `src/lineup.rs` | Pembagian ruang dan pemilihan tingkat tampilan |
| `src/render.rs`, `src/canvas.rs` | Gambar dengan GDI |
| `src/sky.rs`, `src/scene.rs` | Ikon cuaca dan langit bergerak di pop-up |
| `src/paint.rs` | Peran warna tiap modul dan warna pilihan pengguna |
| `src/modules/` | Data dan perilaku tiap modul |
| `src/clips/` | Perekam clipboard, penyimpanannya, dan shortcut |
| `src/work/` | Perekam Mode Kerja, catatannya, dan laporan |
| `src/shelf/` | Isi rak file, dan seret masuk serta keluar |
| `src/popup/` | Pop-up dan menu klik kanan |
| `src/settings/` | Aplikasi pengaturan dengan egui |
| `src/update.rs`, `src/install.rs` | Pembaruan dan pemasangan |

Menambah modul: buat `src/modules/nama.rs` yang mengimplementasikan trait `Module`, daftarkan di `IDS` dan `all()` dalam `src/modules/mod.rs`, isi ikonnya di `glyph()`, lalu penjelasannya di `about()` dalam `src/settings/mod.rs`. `view()` harus mengisi ketiga tingkat `Detail`, makin ringkas makin sempit. Pekerjaan lambat harus di thread sendiri, karena thread UI widget tersambung ke taskbar.

Merilis: naikkan versi di `Cargo.toml`, tulis perubahannya di `CHANGELOG.md`, tambahkan fitur barunya ke `NEWS` di `src/news.rs` supaya diberi titik, lalu dorong tag `vX.Y.Z`. GitHub Actions mengetes, membangun, dan menerbitkannya.

</details>

## Lisensi

[MIT](LICENSE). Data cuaca dari [Open-Meteo](https://open-meteo.com), nama tempat dari [OpenStreetMap](https://www.openstreetmap.org/copyright), gempa dari [BMKG](https://www.bmkg.go.id), dan lirik dari [LRCLIB](https://lrclib.net).
