# Contributing to Sakala CLI

Terima kasih sudah mau membantu. CLI ini memegang token orang lain, jadi perubahan yang kecil, teruji, dan mudah direview paling cepat masuk.

Pertanyaan dan ide besar dibahas dulu di [Discussions](https://github.com/gmedia/sakala/discussions). Sakala adalah project open-source yang didukung GMEDIA sebagai founding sponsor dan infrastructure supporter; hindari sebutan "produk GMEDIA".

## Mulai

Butuh Rust 1.89 atau lebih baru dan compiler C (untuk `aws-lc-rs`, pustaka kriptografi di balik TLS).

```bash
cargo run -- --help
make check        # format, clippy, dan test, sama dengan CI
```

Test tidak butuh server atau token. Untuk mencoba dengan API sungguhan, jalankan `sakala-api` di komputermu dengan `SAKALA_API_TOKENS_ENABLED=true`, lalu `cargo run -- login --api-url http://localhost:8000`. Isi `SAKALA_CONFIG_DIR` supaya config aslimu tidak tersentuh.

## Susunan kode

| Bagian | Isi |
| --- | --- |
| `src/cli.rs` | Argumen, teks bantuan, dan pesan salah pemakaian |
| `src/commands/` | Satu modul per kelompok perintah |
| `src/api/` | Alamat, request, retry, error, dan tiap endpoint Token API |
| `src/follow.rs` | Mengikuti deployment dan log dengan polling |
| `src/output.rs`, `src/text.rs` | Satu-satunya jalan ke terminal: membersihkan karakter kontrol dan menyamarkan token |
| `src/config.rs`, `src/token.rs` | File config dan tipe token |
| `tests/` | Setiap perintah, dijalankan terhadap mock server yang memeriksa kontrak |

## Aturan yang dijaga

- Token tidak boleh muncul di output, error, atau `Debug`. Pakai tipe `Token`, dan cetak hanya lewat `Ui`.
- Teks dari server dianggap tidak tepercaya. Untuk manusia lewat `Ui::line` atau `Ui::table`, yang membersihkannya; untuk mesin lewat `Ui::json`, tanpa mengubah isinya.
- Hanya `GET` dan request dengan `Idempotency-Key` yang diulang otomatis.
- Field dan nilai enum yang tidak dikenal tidak boleh membuat CLI gagal. Enum dibaca sebagai string.
- Pesan untuk pengguna ditulis dalam bahasa Indonesia yang biasa dipakai: apa yang terjadi, lalu apa yang bisa dilakukan. Nama di kode dan komentar berbahasa Inggris.

## Kontrak API

`api/token-v1.json` adalah salinan kontrak dari `sakala-api`. Mock server di test memeriksa setiap request CLI dan setiap fixture terhadapnya, dan workflow `contract` memeriksa setiap minggu apakah salinannya tertinggal. Perbarui dengan `scripts/update-contract.sh`, jangan diedit manual.

## Golden file

Output yang dibandingkan ada di `tests/cli/snapshots/`. Bila perubahan output memang disengaja, tulis ulang lalu baca diff-nya:

```bash
INSTA_UPDATE=always cargo test
```

## Dependency

Tambahkan dengan `cargo add`, pilih versi yang sudah terbit paling tidak 7 hari, dan catat alasannya di [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md). Dependency yang butuh compiler lebih baru menaikkan `rust-version` di PR yang sama.

## Commit dan pull request

Pakai [Conventional Commits](https://www.conventionalcommits.org), misalnya `feat(logs): add --process`. Tulis perubahan yang terasa pengguna di `CHANGELOG.md` bagian `[Unreleased]`, dan sertakan test untuk perilaku yang berubah.

## Rilis

Hanya maintainer yang merilis. Langkahnya ada di [docs/RELEASING.md](docs/RELEASING.md).
