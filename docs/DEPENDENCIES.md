# Dependency dan alat rilis

Dokumen ini mencatat kenapa setiap dependency dipilih dan bagian mana yang ditulis sendiri. Semua diperiksa di crates.io pada 22 Desember 2026: nama dan repository-nya benar, masih dirawat, dan lisensinya permisif (`option-ext`, dibawa `dirs`, memakai MPL-2.0). Versi di `Cargo.lock` waktu itu semuanya sudah terbit paling tidak 7 hari.

## Yang diadopsi

| Kebutuhan | Pilihan | Alasan |
| --- | --- | --- |
| Argumen dan completion | `clap`, `clap_complete` | Sama dengan sakala-agent; completion dibuat dari definisi yang sama |
| HTTP dan TLS | `ureq` 3 dengan `rustls` | CLI ini mengirim satu request pada satu waktu, jadi client sinkron cukup dan tidak menarik runtime async seperti `reqwest`. TLS-nya Rust, sehingga binary Linux bisa statis |
| Sertifikat | fitur `platform-verifier` di `ureq` | Memakai daftar CA sistem operasi, yang dibutuhkan server sendiri dengan CA internal |
| Jeda retry | `backon` | Sama dengan sakala-agent; menghitung backoff eksponensial dengan jitter |
| Input tersembunyi | `rpassword` | Berjalan di Linux, macOS, dan Windows |
| Folder config | `dirs` | Lokasinya persis seperti di desain. `etcetera` memilih `~/Library/Preferences` di macOS |
| Tulis atomik | `tempfile` | Membuat file bermode 0600 dan menggantinya lewat rename, juga di Windows |
| Waktu, zona waktu, `--since 1h` | `jiff` | Satu crate untuk RFC 3339, tanggal HTTP di `Retry-After`, durasi, dan zona waktu sistem |
| Alamat | `url` | Parser standar WHATWG, dengan encoding per segmen path |
| Tabel | `comfy-table` tanpa fitur terminal | Menghitung lebar karakter Unicode |
| Warna | `anstyle`, `anstream` | Sudah dibawa `clap`; mengenal `NO_COLOR` dan konsol Windows, dan membuang escape sequence |
| `Idempotency-Key` | `uuid` | UUID v4 |
| JSON | `serde`, `serde_json` dengan `preserve_order` | Urutan field API tetap di `--json` |
| Test | `wiremock`, `jsonschema`, `insta` | Mock server, validasi JSON Schema 2020-12 (dipakai OpenAPI 3.1), dan golden file |

## Yang ditulis sendiri

- **Loop retry** (`src/api/client.rs`), sekitar 25 baris. `backon` versi blocking tidak bisa menunggu selama `Retry-After`; yang bisa hanya versi async. Jedanya tetap dihitung `backon`.
- **Pembersih teks terminal** (`src/text.rs`). `anstream` membuang escape sequence yang utuh, lalu filter per karakter menjamin tidak ada karakter kontrol yang tersisa. Penanda arah teks Unicode, yang bisa membalik urutan huruf, juga dibuang di sini.
- **Tipe `Token`** (`src/token.rs`). Pola dan penyamarannya khusus Sakala.
- **Model respons** (`src/api/models.rs`). Hanya field yang ditampilkan ke manusia yang ditulis. Client hasil generate dari OpenAPI membuat enum tertutup, sedangkan kontrak meminta nilai baru ditoleransi. Kesesuaiannya dijaga test terhadap `api/token-v1.json`.

OS keychain belum dipakai: di Linux tanpa desktop, WSL, dan CI biasanya tidak ada Secret Service.

## Pipeline rilis: ditulis sendiri, bukan cargo-dist

[cargo-dist](https://github.com/axodotdev/cargo-dist) 0.34.0 aktif dirawat dan bisa membangun semua target ini, tetapi berbenturan dengan aturan rilis Sakala:

- Nama file checksum gabungannya tetap `sha256.sum`. Rilis Sakala memakai `SHA256SUMS`, yang dibaca installer dan dokumentasi repository lain.
- Workflow yang dihasilkannya memasang `dist` di setiap job dengan `curl … | sh`, tanpa memeriksa hash. Action-nya bisa dipin dengan SHA, langkah ini tidak.
- `release.yml` menjadi file yang dibuat ulang alat itu, sehingga izin per job dan urutan verifikasi tidak bisa diatur di sana.

Gantinya adalah `package.yml` dan `scripts/package.sh`: setiap target dibangun di runner sistem operasinya sendiri, dan hanya action resmi GitHub serta pemasang toolchain yang dipakai. Workflow yang sama berjalan di setiap pull request, jadi pengemasan sudah teruji sebelum ada tag.

Keputusan ini layak ditinjau lagi bila nanti dibutuhkan installer PowerShell, Homebrew, atau Scoop, yang dibuat cargo-dist secara otomatis.
