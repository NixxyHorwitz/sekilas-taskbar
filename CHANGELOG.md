# Catatan perubahan

Versi mengikuti [Semantic Versioning](https://semver.org/lang/id/).

## 2.5.1

- Penanda fitur baru: setelah diperbarui, halaman yang ada barunya diberi titik oranye di aplikasi pengaturan, lengkap dengan daftar "Yang baru" di Beranda. Titiknya hilang setelah halamannya dibuka

## 2.5.0

- Modul baru: rak file. Seret file, folder, foto dari web, tautan, atau teks ke modulnya, lalu lempar lagi ke aplikasi lain. Foto dari web tidak perlu diunduh dulu, dan WebP atau AVIF diubah menjadi PNG supaya bisa dibuka di mana saja
- Modul baru: Mode Kerja. Merekam sesi kerja lalu merangkumnya: aplikasi yang paling lama dan paling sering dipakai, data naik dan turun, tugas selesai, rentang fokus terpanjang, lama mikrofon menyala, unduhan, dan commit git
- Laporan mingguan dari semua sesi Mode Kerja, yang bisa disalin sebagai teks
- Penjaga fokus: aplikasi pengganggu pilihan sendiri diminimalkan selama timer fokus berjalan. Awalnya mati
- Modul baru: Modul Pintar. Satu tempat yang isinya berganti ke yang sedang penting, seperti lagu, Pomodoro, pengingat, hujan, atau baterai lemah. Gulir untuk memilih sendiri
- Pomodoro menjeda diri kalau kamu pergi, dengan batas diam yang bisa diatur. Video dan rapat bisa tetap dihitung
- Pomodoro punya pop-up berisi tombol, tugas yang sedang difokuskan, dan grafik seminggu
- Waktu fokus tercatat per tugas. Pilih tugasnya di to-do, dan Pomodoro menambahkan waktunya ke situ
- Hemat baterai: tanpa charger, animasi berhenti dan pembacaan data melambat. Bisa diatur di Umum
- Mencopot dan memasang ulang ikut mengurus folder rak dan rekaman Mode Kerja

## 2.4.0

- Lirik berjalan di taskbar dan pop-up lagu. Klik satu baris untuk melompat ke bagian itu. Awalnya mati, nyalakan lewat klik kanan pada modul lagu
- Modul baru: clipboard. Teks, gambar, dan file yang disalin tersimpan 30 hari walaupun laptop dimatikan, bisa dicari, disematkan, dan ditempel lagi. `Ctrl+Alt+V` menempel yang terakhir, `Ctrl+Alt+C` membuka riwayatnya
- Cuaca bergerak: langit di pop-up menampilkan hujan, angin, awan, petir, salju, dan bintang sesuai keadaannya, dan ikon di taskbar ikut hidup
- Warna semua modul bisa diganti: warna utama, tulisan, latar, sampai warna tiap statistik, tingkat gempa, dan matahari. Bisa per modul atau sekaligus lewat halaman Tampilan
- Modul baru: penjaga laptop, yang memberi tahu saat RAM, prosesor, suhu, atau disk kelewat batas, sekaligus aplikasi penyebabnya
- Modul baru: penanda mikrofon dan kamera, lengkap dengan aplikasi yang memakainya
- Modul baru: info gempa dari BMKG, dengan jarak dari kota pilihan
- Cuaca memberi tahu sebelum hujan dan menampilkan hujan tiga jam ke depan
- Lokasi cuaca bisa dipilih sampai kecamatan, atau dengan koordinat
- To-do punya pengingat. Cukup tulis seperti "besok jam 9 kirim laporan" atau "tiap senin rapat"
- Ikon putar dan jeda langsung berganti saat diklik
- Mengklik notifikasi membuka modul yang mengirimnya
- Menu utama lebih lebar supaya semua modul muat
- Semua pengambilan data dari internet bergantian lewat satu antrean
- Menggambar modul dan pop-up jauh lebih cepat, dan kipas yang berputar memakai tenaga lebih sedikit

## 2.3.1

- Tombol lagu dan tombol ikon lain sekarang terasa: menyala halus saat ditunjuk mouse, mengecil saat ditekan, lalu memantul. Berlaku di taskbar, pop-up, dan laci, dan mengikuti setelan animasi Windows
- Lebih ringan: bagian GPU yang menganggur jarang ditanya, dan modul internet tidak lagi membaca semua kartu jaringan tiap kali
- Pembacaan melambat sendiri selama ada aplikasi layar penuh atau laptop terkunci

## 2.3.0

- Modul baru: gabungan statistik sistem, volume, mikrofon, kalender, stopwatch, jadwal salat, dan tombol cepat
- Setiap modul punya beberapa gaya, dipilih dari klik kanan atau aplikasi pengaturan
- Tampilan to-do yang baru, dengan beberapa gaya untuk Lengkap, Ringkas, dan Mini
- Modul bisa digabung: seret ke atas modul lain, tahan sebentar, lalu lepas. Hasilnya sebuah laci
- CPU, RAM, GPU, dan statistik lain yang digabung menampilkan pop-up detail, termasuk aplikasi terberat
- Modul merapat sendiri saat ada ruang kosong. Bisa dimatikan lewat "Rapikan otomatis"
- Angka pada gaya jam lipat benar-benar melipat saat berganti
- Volume per aplikasi, dan gulir di atas modul untuk mengubah volume
- Tombol lagu yang tidak didukung pemutarnya tampil nonaktif, dan Sekilas memberi tahu kalau pemutarnya tidak merespons
- Pilihan pemutar saat ada beberapa yang terbuka
- Memperbaiki aplikasi yang bisa tertutup sendiri saat menggambar teks kosong
- Memperbaiki jam dunia yang kadang tetap kosong
- Memperbaiki menu GPU yang terlalu tinggi di laptop dengan dua GPU

## 2.2.2

- Memperbaiki notifikasi yang tidak muncul di 2.2.1, termasuk saat Pomodoro berganti fase

## 2.2.1

- Tawaran pembaruan tetap terbuka sampai dijawab, tidak lagi tertutup sendiri
- Notifikasi memakai logo Sekilas

## 2.2.0

- Logo baru, dan warna aplikasi yang mengikutinya
- Menu klik kanan sendiri: semua pilihan langsung terlihat tanpa submenu
- Sekilas memberi tahu saat ada versi baru, dan memasangnya kalau disetujui
- Pop-up lagu yang jauh lebih ringkas

## 2.1.0

- Tiap modul punya tampilan Lengkap, Ringkas, dan Mini yang dipilih otomatis sesuai ruang
- Ukuran tiap modul bisa diatur dari 70 sampai 125 persen, juga dengan Ctrl+gulir
- Modul laci untuk menyimpan modul lain di balik satu tombol
- Pop-up lagu dengan cover, progres, dan kontrol lengkap
- Enam gaya Pomodoro

## 2.0.0

- Aplikasi pengaturan dengan peta taskbar dan pratinjau langsung
- Modul to-do dan catatan, kipas, internet, penyimpanan, baterai, jam dunia, dan hitung mundur
- Pemasangan ke Windows tanpa hak admin
