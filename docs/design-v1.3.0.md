# Iwaks v1.3.0 — Desain: UI baru, Repo, Extension, Search + Download

> Status: **disetujui user** (brainstorming 2026-12-24) dan sudah diimplementasikan (#34–#51).
> Rencana pengerjaan: `docs/ROADMAP-2026-v1.3.0.md`. Dasar aplikasi: `docs/design.md`.

## 1. Rangkuman pemahaman

- **Apa:** sistem repo + extension, search dan download, serta UI baru dengan lima menu.
- **Untuk siapa:** user sendiri dan pengguna publik di GitHub.
- **Alur utama:** tambah repo → pasang extension → cari → unduh hi-res → tersimpan dan muncul di Library.
- **Sumber:** bebas ditentukan pengguna lewat URL repo berformat Iwaks. Tidak ada repo yang aktif otomatis.
- **Uji coba:** repo `iwaks-extensions` berisi extension Internet Archive (282.210 item audio berformat "24bit Flac" saat dicek 2026-12-24).
- **Non-goal:** streaming dari Search, login ke layanan berbayar, paket `.sflx` atau konverternya, dan fungsi pembuka DRM.

## 2. Asumsi

| Area | Asumsi |
|---|---|
| Offline | Tanpa extension terpasang, Search dan Repo tidak membuat koneksi apa pun |
| Privasi | Tanpa telemetri; kata pencarian hanya dikirim ke extension yang aktif |
| Performa | Maksimal 3 unduhan bersamaan; pemutaran tidak boleh tersendat |
| Keandalan | Satu extension error tidak menjatuhkan yang lain; tidak ada file rusak di Library |
| Update extension | Manual lewat tombol; domain baru harus disetujui ulang |
| Data lama | Library, playlist, dan pengaturan 0.3.0 tetap utuh |

## 3. Catatan keputusan

Nomor melanjutkan `design.md` §3.

| # | Keputusan | Alternatif | Alasan |
|---|---|---|---|
| D18 | Repo terbuka untuk URL apa pun berformat Iwaks, tanpa daftar putih | Repo bawaan / daftar kurasi | Pilihan user |
| D19 | Format extension milik Iwaks, tidak kompatibel dengan `.sflx` | Kompatibel dengan registry Mornye | Registry itu mengambil lagu dari layanan berbayar dan membuka DRM; tidak layak untuk rilis publik |
| D20 | Repo uji = Internet Archive | Jellyfin/Subsonic, Jamendo | Tanpa akun, menyediakan FLAC 24-bit |
| D21 | Tampilan kami diganti penuh; Mochiy Pop One untuk judul, Inter untuk daftar dan kontrol | Serif kami (Georgia) untuk judul, diganti user 2026-12-25; struktur saja | Pilihan user; daftar padat tetap mudah dipindai |
| D22 | JavaScript di QuickJS | WebAssembly; deklaratif JSON | Mudah ditulis siapa pun, cukup fleksibel, tetap terisolasi |
| D23 | Queue menjadi panel dari player bar | Menu tersendiri | Lima menu utama saja; halaman tidak berganti |
| D24 | Speed, sleep timer, EQ, ReplayGain digabung ke panel Sound | Tombol terpisah | Player bar terlalu padat |
| D25 | Iwaks yang mengunduh dan menulis file, bukan extension | Extension menulis file | Extension tidak perlu akses disk |
| D26 | UI dikerjakan lebih dulu | Extension dulu | Halaman Repo dan Search tidak dibangun dua kali |

**Amendemen 1.3.2 (pilihan user):**

- **D19:** repo Mornye dan paket `.sflx` kini diterima. Keduanya diterjemahkan ke format Iwaks lalu melewati pemeriksaan yang sama. Pembuka DRM tetap non-goal: lagu terenkripsi ditolak.
- **D25:** extension Mornye boleh menulis file, tetapi hanya di folder sementara milik satu unduhan. Iwaks tetap yang memeriksa, memberi tag, dan memindahkan lagu ke Library.

## 4. UI

### 4.1 Hierarki

| Menu | Isi |
|---|---|
| Home | Lagu terakhir (elemen utama), baru ditambahkan, playlist. Library kosong → *Add music folder* |
| Library | Tab Songs, Albums, Artists, Folders, Playlists; tab dan posisi scroll terakhir diingat |
| Repo | Kolom URL, daftar extension per repo |
| Search | *In your library*, *From extensions*, dan unduhan aktif |
| Settings | Appearance, Audio, Library, Downloads |

Settings tetap di bagian bawah sidebar. Queue dan Sound dibuka dari player bar.

### 4.2 Token warna

`DESIGN-HANDOFF.md` hanya berisi component kit kami untuk tema terang; tidak ada layar pemutar musik. Tema gelap di bawah dirancang untuk Iwaks. Nama token yang ada dipertahankan, hanya nilainya yang berubah.

| Token | Light | Dark |
|---|---|---|
| `--bg` | `#f5f4ed` | `#141413` |
| `--surface` | `#faf9f5` | `#1e1e1c` |
| `--sidebar` | `#eeece2` | `#0f0f0e` |
| `--ice` (aktif) | `#e4ecf5` | `#24303f` |
| `--ink` (aksen) | `#1b365d` | `#9fbbe0` |
| `--on-ink` | `#faf9f5` | `#141413` |
| `--text` | `#141413` | `#f0eee6` |
| `--text-dim` | `#504e49` | `#b0aea5` |
| `--danger` | `#8a3a30` | `#e59a8f` |

Semua pasangan teks/latar di atas terukur minimal 5.96:1. Aksen hanya untuk aksi utama, menu aktif, dan progress.

- **Font judul:** Mochiy Pop One, dibundel (satu bobot yang sudah tebal, mencakup kana dan kanji). Dipakai untuk judul halaman, album, dan lagu yang sedang diputar.
- **Font lainnya:** Inter seperti sekarang.
- **Radius:** 4 / 8 / 12 / 16 px dan pill.

### 4.3 Player bar dan mini player

- Player bar: art + judul, kontrol + seek, lalu Shuffle/Repeat, Queue, Sound, Lyrics, Mini player, Volume.
- Mini player tetap sekitar 320×160 dengan fungsi sekarang, ditambah progress bar.
- Saat dijeda, judul lagu tetap tampil (sekarang berubah menjadi "Iwaks").

### 4.4 Gerakan (prinsip `apple-design`)

- Tombol merespons saat ditekan.
- Panel masuk dan keluar lewat jalur yang sama, dan bisa dibalik di tengah jalan.
- Pindah menu dan pintasan keyboard tanpa animasi.
- `prefers-reduced-motion` memakai fade singkat; `prefers-reduced-transparency` memakai latar solid.

## 5. Repo dan extension

### 5.1 Registry

Kolom URL menerima repo GitHub, halaman `blob`, atau URL raw. Hanya HTTPS.

```json
{
  "format": "iwaks-registry",
  "version": 1,
  "name": "Iwaks Extensions",
  "extensions": [{
    "id": "internet-archive",
    "name": "Internet Archive",
    "version": "1.0.0",
    "minAppVersion": "1.3.0",
    "url": "https://…/internet-archive.iwx",
    "sha256": "…"
  }]
}
```

`format` selain `iwaks-registry` ditolak dengan pesan yang jelas. Menghapus repo tidak menghapus extension yang sudah terpasang.

### 5.2 Paket `.iwx`

ZIP berisi `manifest.json`, `index.js`, dan ikon opsional. Entri lain, path absolut, dan `..` ditolak.

```json
{
  "id": "internet-archive",
  "name": "Internet Archive",
  "version": "1.0.0",
  "apiVersion": 1,
  "domains": ["archive.org", "*.archive.org"],
  "localNetwork": false,
  "settings": []
}
```

### 5.3 API extension

```js
search({ query, page })
// → { items: [{ id, title, artist, album, durationMs, coverUrl, license, qualities }], nextPage }

resolve({ id })
// → { options: [{ id, label, format, bitDepth, sampleRate, sizeBytes, url, headers }],
//     tags: { title, artist, album, albumArtist, trackNo, discNo, year, genre }, coverUrl }
```

Fungsi yang disediakan Iwaks: `http`, `settings`, `storage` (1 MB), dan `log`. Tidak ada akses file, proses, atau dekripsi.

```js
http(url, { method: "GET" | "POST", headers, body })  // { status, url, headers, body }, body berupa teks
settings.server                                     // hanya baca
storage.get(key) / storage.set(key, value) / storage.remove(key)
log(...)
```

### 5.4 Batas sandbox

| Hal | Batas awal |
|---|---|
| Waktu | 30 detik per panggilan |
| Memori | 64 MB per extension |
| Respons `http` | 10 MB |
| Domain | Sesuai manifest, dicek ulang di setiap redirect, termasuk URL unduhan dan cover |
| Jaringan lokal | Ditolak berdasarkan alamat IP hasil resolve, kecuali `localNetwork` disetujui |
| Rahasia | Kolom bertipe `secret` dienkripsi dengan DPAPI Windows |

SHA-256 membuktikan file cocok dengan registry, **bukan** bahwa pembuatnya bisa dipercaya. Layar pemasangan menampilkan asal repo dan domain yang diminta.

### 5.5 Pemasangan

1. Unduh, cek SHA-256, baca manifest.
2. Tampilkan izin; pengguna menyetujui atau membatalkan.
3. Simpan ke database dalam satu transaksi. Kalau gagal, versi lama tetap dipakai.

Status: *Install, Installing, Installed, Update available, Disabled, Error*.

## 6. Search dan unduhan

- Hasil lokal muncul saat mengetik; extension dipanggil saat **Enter**. *(Diganti di v1.3.3: setelah jeda ketik 0,5 detik, dan saat Search dibuka. Lihat Amendemen v1.3.3 di `docs/design.md`.)*
- Tiap extension tampil begitu siap. Yang gagal menampilkan error dan *Retry* di bagiannya sendiri.
- Tanpa extension, Search tetap mencari di Library dan menautkan ke Repo.
- Lagu yang pernah diunduh diberi tanda *In library*, berdasarkan pasangan extension + id.

Status unduhan: `Queued → Downloading → Checking → Saved`, atau `Failed / Cancelled`.

1. Pilih kualitas; pilihan terakhir diingat.
2. Tulis sebagai `.part` di folder tujuan.
3. Pastikan isinya audio, lalu baca bit depth dan sample rate aslinya.
4. Isi tag dan cover yang kosong tanpa menimpa yang ada dan tanpa membuat `.bak`.
5. Ganti nama, lalu daftarkan ke Library tanpa scan ulang.

- **Lokasi:** `Music\Iwaks\Artist\Album\01 - Title.ext`, bisa diubah. Karakter dan nama terlarang Windows dibersihkan; file lama tidak pernah ditimpa.
- **Hi-Res:** lossless dengan bit depth > 16-bit **atau** sample rate > 48 kHz, dibaca dari file, bukan dari klaim extension.
- **Aplikasi ditutup:** antrean tersimpan; dilanjutkan dengan HTTP Range bila didukung, atau diulang.
- **Disk penuh / koneksi putus:** `Failed` dengan pesan jelas dan *Retry*.

## 7. Perubahan arsitektur

- **Crate baru `crates/extensions`:** registry, pemasangan, sandbox, dan antrean unduhan. Aturan "hanya `crates/cover` yang menyentuh jaringan" menjadi `crates/cover` **dan** `crates/extensions`.
- **`crates/player` tidak disentuh.**
- **`crates/tags`:** fungsi baru untuk mengisi tag kosong dan menulis cover, tanpa `.bak`.
- **Database v5:** kolom `tracks.added_at` (data lama diisi dari `modified_at`), serta tabel riwayat putar, repo, extension, dan unduhan. Hanya menambah.
- **Backup:** 0.3.0 menolak database v5, jadi file v4 disalin sebelum migrasi.
- **CSP:** `tauri.conf.json` saat ini `"csp": null`; harus diaktifkan sebelum konten extension ditampilkan. Cover extension diambil lewat Rust, bukan langsung oleh WebView.

## 8. Pengujian

- **Rust:** server HTTP lokal untuk hash salah, redirect ke domain terlarang, IP lokal, ZIP berbahaya, script tanpa akhir, memori berlebih, dan unduhan terputus.
- **Migrasi:** database v1–v4 terbuka dengan data utuh.
- **Frontend:** semua status Repo, Search, dan unduhan; kontras token di kedua tema.
- **CI:** tidak pernah menghubungi Internet Archive. Tes langsung hanya manual.
- **Uji akhir:** tambah repo → pasang → unduh FLAC 24-bit → putar tanpa internet.

## 9. Risiko

| Risiko | Penanganan |
|---|---|
| Extension berbahaya | Sandbox, izin domain, tanpa akses file |
| Pengguna memasang extension yang melanggar hak cipta | Iwaks tidak menyertakan atau merekomendasikannya; tidak ada API dekripsi |
| API sumber berubah | Extension diperbarui tanpa merilis Iwaks |
| UI baru merusak fitur lama | UI dikerjakan dan diuji sebagai tahap pertama |
| Kembali ke 0.3.0 setelah update | Backup database v4 |
