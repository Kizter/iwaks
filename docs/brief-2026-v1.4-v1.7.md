# Iwaks setelah 1.3.4: suara, lirik, info lagu, mini player

* **Penulis:** kizter
* **Tanggal:** 2026-12-28
* **Status:** draf untuk disetujui. Belum ada kode yang diubah.

## Ringkasan

Pengguna mendengarkan lewat DAC USB + IEM dan headphone wireless. Empat kebutuhan yang dibahas:

1. **Suara:** bisa memilih suara asli file atau suara yang disesuaikan sendiri, dan pilihannya diingat per perangkat.
2. **Lirik:** lirik tidak muncul untuk lagu Inggris maupun Jepang. Dari 35 file yang dicek, tidak ada `.lrc` dan hanya satu yang tampaknya berisi lirik.
3. **Info lagu:** metadata lagu dan info file di panel Now playing.
4. **Mini player:** mode ringkas dan mode kotak.

## Analisis

Tujuh peninjau independen membaca rancangan dan kode. Butir bertanda **[cek]** saya pastikan sendiri di kode. Butir bertanda **[probe]** dicoba peninjau pada libmpv bawaan Iwaks tanpa perangkat audio. Belum ada yang diuji di DAC atau headphone pengguna.

### Bug yang sudah ada di 1.3.4

| Bug | Bukti |
|---|---|
| Setelah ganti perangkat output, crossfade bisa membuka perangkat lama, karena hanya pemutar aktif yang diperbarui | **[cek]** `crates/player/src/player/mod.rs:1074`, `engine.rs:87` |
| Settings menyebut mode eksklusif "Bit-perfect", padahal EQ, ReplayGain, dan volume tetap bekerja | `src/Settings.tsx:344` |
| Lagu dengan sample rate berbeda bisa dikonversi, karena output mengikuti lagu pertama (`gapless-audio=yes`) | **[cek]** `engine.rs:276`; **[probe]** lagu 96 kHz keluar sebagai 44,1 kHz |
| Mengubah ukuran jendela utama menutup mini player yang dibuka manual | **[cek]** `src-tauri/src/lib.rs`, `sync_mini` |
| Mengubah EQ saat lagu berjalan bisa menimbulkan bunyi klik | **[probe]** lonjakan sampel 0,169, dibanding 0,007 pada nada biasa |
| `.lrc` yang bukan UTF-8 (misalnya Shift-JIS) gagal dibaca dan terlihat seperti tidak ada lirik | `crates/tags/src/lyrics.rs:82`, `src-tauri/src/lib.rs:611` |
| Panel Now playing tetap menampilkan data lama setelah tag diedit | `src-tauri/src/lib.rs:617` |

### Risiko utama

**Volume melonjak di IEM.** Mode Asli melewati volume aplikasi. Dari volume 50 ke penuh, suara naik sekitar 18 dB. Sesi terakhir juga langsung diputar saat Iwaks dibuka **[cek]** (`src-tauri/src/persist.rs`, `play_tracks`), jadi peringatan di tombol saja tidak cukup.

**Pengaturan bisa tertimpa.** Kecepatan dan ReplayGain disimpan dari keadaan pemutar saat itu **[cek]**. Kalau Mode Asli mematikannya, nilai "mati" ikut tersimpan. Pilihan pengguna dan nilai yang sedang diterapkan harus dipisah.

**Label bit-perfect harus terbukti.** Mode eksklusif bisa memilih format lain kalau DAC menolak format file.

**Lirik yang salah.** Lagu cover sering berjudul sama dengan aslinya. LRCLIB baru diuji dengan dua lagu.

**Nama file bisa terkirim.** Kalau tag judul kosong, Iwaks memakai nama file sebagai judul.

### Pertentangan dan penyelesaiannya

| Pertentangan | Penyelesaian | Biaya |
|---|---|---|
| Bit-perfect dan volume aman | Jeda, tampilkan kenaikan dB, minta konfirmasi, baru pindah | Satu langkah tambahan |
| Otomatis per perangkat dan mudah ditebak | Iwaks hanya mengingat pilihan pengguna; perangkat baru selalu Mode Sesuaikan | DAC harus dipilih langsung sekali |
| Banyak kontrol dan tampilan sederhana | Preset, bass, treble, dan balance di depan; sisanya di bagian lanjutan | Satu klik lagi untuk kontrol lanjutan |
| Privasi dan lirik online | Mati secara bawaan; mencari hanya saat lirik dibuka | Menunggu sebentar saat pertama kali |
| Lirik ketemu dan lirik benar | Otomatis hanya kalau judul, artis, dan durasi cocok | Lebih sering memilih manual |

**Hasil ideal:** pengguna memilih sekali untuk tiap perangkat, tidak pernah dikejutkan oleh volume, dan setiap label sesuai dengan yang sebenarnya terjadi.

## Tujuan dan Bukan Tujuan

### Termasuk

**Suara**
- Dua mode: **Asli** ("file dikirim tanpa diubah") dan **Sesuaikan** ("volume dan efek bekerja").
- Mode Asli hanya untuk perangkat yang dipilih langsung, bukan "System default" atau Bluetooth. Kalau jenis perangkat tidak diketahui, Iwaks mengatakannya.
- Mode Asli selalu mulai dalam keadaan dijeda, termasuk saat Iwaks dibuka dan saat perangkat berganti.
- Kalau DAC tercabut, lagu dijeda dan tidak pindah sendiri ke speaker.
- Kalau mode eksklusif gagal dibuka, lagu tetap dijeda dan pengguna memilih: coba lagi atau pakai Mode Sesuaikan.
- "Bit-perfect" hanya tampil kalau file lossless, tidak ada efek, dan format output cocok. Selain itu alasannya ditulis, misalnya "Dikonversi ke 48 kHz".
- EQ 5, 10, 15, dan 31 band. Tiap jumlah band punya kurva sendiri. 15 dan 31 band memakai tampilan lebar.
- Preamp, bass, treble, balance, automatic headroom, limiter, dan kompresor (threshold, ratio, attack, release).
- Impor preset parametrik Equalizer APO / AutoEq. Preset bawaan dan simpanan pengguna tetap ada.

**Lirik**
- Setting "Online lyrics", bawaan mati. Penjelasannya menyebut judul, artis, durasi, dan alamat IP.
- Urutan: `.lrc` atau lirik di file, simpanan lokal, lalu LRCLIB.
- Pencarian manual dengan teks yang bisa diedit. Pilihan pengguna diingat.
- Keadaan yang dibedakan: mencari, tidak ketemu, offline, file lokal rusak, instrumental.
- Tombol untuk menghapus lirik tersimpan. File musik tidak pernah diubah.

**Info lagu**
- Judul, artis, album, tanggal rilis, genre, komposer, format, bitrate, sample rate, bit depth, ukuran, lokasi.
- Dibaca dari file, dan bagian detail bisa dilipat supaya antrean tetap terlihat.

**Mini player**
- Mode ringkas dan kotak, posisi dan pilihan diingat. Acak dan pilihan playlist dipertahankan.
- Bisa dipakai dengan keyboard.

### Tidak termasuk

- Akses USB langsung tanpa driver Windows.
- Dolby Atmos, lirik per kata, biografi artis.
- Baris `GraphicEQ` dan perintah `Include`, `Channel`, `If`, `Convolution` di file preset. File seperti ini ditolak dengan alasan yang jelas.

## Alternatif yang Dipertimbangkan

| Pilihan | Keputusan |
|---|---|
| Direct USB | Tidak dipakai. Mode eksklusif sudah bisa mengirim data tanpa diubah, dan libmpv tidak menyediakan akses USB langsung. |
| Paxsenix | Ditunda. Pencarian lagunya menolak (403), dan sebagian endpoint butuh izin pemilik. |
| LyricsPlus | Tidak dipakai. Server utamanya mati (530). |
| Better Lyrics | Tidak dipakai. Belum ditemukan API publik untuk aplikasi lain. |
| Membuang EQ 5/15/31, kompresor, limiter, bass/treble, dan mode kotak | Disarankan satu peninjau. Tidak diikuti tanpa persetujuan, karena semuanya permintaan pengguna. |
| Mengubah mode eksklusif lama menjadi Mode Asli secara otomatis | Ditolak karena bisa memicu lonjakan volume. |
| Menambah kolom ke format preset lama | Ditolak. Iwaks 1.3.4 akan memotong 31 band menjadi 10 dan salah frekuensi. |

## Keputusan dan Tahapan

### Keputusan teknis

1. Preset dan profil baru disimpan di kunci baru yang berversi. Data 1.3.4 tidak disentuh.
2. Satu fungsi menghitung semua pengaturan output, dan satu perintah menerapkannya ke semua pemutar.
3. Kode jaringan lirik masuk ke `iwaks-cover`, supaya aturan "hanya dua crate boleh memakai jaringan" tetap berlaku. Satu peninjau lebih memilih crate baru.
4. Lirik disimpan di file SQLite terpisah yang boleh dihapus, supaya Iwaks 1.3.4 tetap bisa membuka library.
5. Iwaks mengenalkan diri ke LRCLIB dengan tautan proyek, bukan email, dan mematuhi batas permintaannya.
6. Headroom dihitung dari gabungan semua filter, bukan dari slider tertinggi.
7. Limiter memakai `level=false`, karena bawaannya menaikkan volume **[probe]**.
8. Fitur dinamika mati secara bawaan. EQ 10 band lama harus terdengar sama.
9. README dan `docs/design.md` diperbarui di rilis yang sama dengan lirik online.

### Urutan rilis

Dipilih pengguna pada 2026-12-28: empat rilis bertahap, semua fitur tetap dibuat.

| Rilis | Isi | Syarat sebelum rilis |
|---|---|---|
| **1.4.0** | Lirik online, info lagu, perbaikan bug yang tidak bergantung pada mode suara, koreksi label "Bit-perfect" | Tidak ada permintaan internet saat setting mati; 1.3.4 tetap bisa membuka library |
| **1.5.0** | Mode Asli dan Sesuaikan, ingatan per perangkat, pengaman volume | Diuji pengguna di DAC dan headphone wireless |
| **1.6.0** | EQ baru, tone, balance, dinamika, impor preset | Preset lama menghasilkan suara yang sama |
| **1.7.0** | Mini player ringkas dan kotak | Bekerja di kedua mode suara pada skala 168% |

### Yang harus diuji sebelum membangun

- **DAC pengguna:** format yang diterima dan dukungan volume hardware.
- **Headphone wireless:** apakah Windows mengenalinya sebagai Bluetooth.
- **Lirik:** tingkat kecocokan pada sekitar 30 lagu pengguna. Ini mengirim judul dan artis ke LRCLIB, jadi perlu izin dulu.
