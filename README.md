# Sakala CLI

Sakala CLI (`sakala`) men-deploy project [Sakala](https://sakala.dev), membaca log, melakukan rollback, dan mengatur variabel dari terminal atau CI, tanpa membuka Console.

> **Belum dirilis.** Token API yang dipakai CLI ini belum dibuka di Sakala. Sebelum itu, `sakala login` menjawab "Token API belum dibuka".

*English readers: see [In English](#in-english).*

## Pasang

Unduh arsip untuk sistemmu dan `SHA256SUMS` dari [halaman rilis](https://github.com/gmedia/sakala-cli/releases), lalu periksa sebelum dipakai:

```bash
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify sakala_0.1.0_linux_x86_64.tar.gz --repo gmedia/sakala-cli
tar -xzf sakala_0.1.0_linux_x86_64.tar.gz
install -m 0755 sakala_0.1.0_linux_x86_64/sakala ~/.local/bin/sakala
```

Baris pertama memastikan unduhannya utuh. Baris kedua, yang butuh [GitHub CLI](https://cli.github.com), memastikan arsip itu dibuat oleh workflow rilis repository ini. Di macOS, ganti baris pertama dengan `shasum -a 256 --check --ignore-missing SHA256SUMS`.

| Sistem | Arsip |
| --- | --- |
| Linux x86_64, ARM64 | `sakala_<versi>_linux_x86_64.tar.gz`, `sakala_<versi>_linux_aarch64.tar.gz` |
| macOS Intel, Apple Silicon | `sakala_<versi>_macos_x86_64.tar.gz`, `sakala_<versi>_macos_aarch64.tar.gz` |
| Windows x86_64 | `sakala_<versi>_windows_x86_64.zip` |

Binary Linux statis, jadi tidak bergantung pada versi distro. Dengan Rust 1.89 atau lebih baru, CLI juga bisa dibuat dari source: `cargo install --locked --git https://github.com/gmedia/sakala-cli`.

## Mulai

Buat token di Console (Pengaturan, tab token API), lalu:

```bash
sakala login                  # tempel token; yang diketik tidak terlihat
sakala projects
sakala deploy toko-kopi       # menunggu sampai selesai sambil menampilkan log
sakala logs toko-kopi -f
```

Project disebut dengan slug atau ID-nya; keduanya ada di `sakala projects`. Isi `SAKALA_PROJECT` supaya tidak perlu menulisnya terus.

| Perintah | Kegunaan |
| --- | --- |
| `login`, `logout [--revoke]`, `whoami` | Menyimpan, menghapus, dan memeriksa token |
| `projects`, `status` | Daftar project, dan keadaan satu project |
| `deploy [--commit SHA] [--force-build] [--no-follow]` | Deploy branch project |
| `redeploy` | Deploy ulang commit yang sedang berjalan, misalnya setelah mengganti variabel |
| `deployments` | Riwayat deployment |
| `rollback [PROJECT] [NOMOR] [--yes]` | Kembali ke deployment sebelumnya, atau ke nomor tertentu |
| `logs [--since 1h] [--search TEKS] [--follow]` | Log aplikasi |
| `logs --build [--deployment NOMOR] [--follow]` | Log build dan perintah rilis; bila deployment gagal, juga output terakhir aplikasi |
| `env list`, `env get`, `env set KEY=VALUE`, `env unset KEY` | Variabel project |
| `completion bash` (atau `zsh`, `fish`, `powershell`, `elvish`) | Skrip completion |

`sakala <perintah> --help` menjelaskan semua pilihannya.

### Kalau deployment gagal

`deploy` menyebut sebabnya dan perintah untuk membaca log-nya. Perintah yang sama ada di `status` dan `deployments`:

```bash
sakala logs toko-kopi --build --deployment 13
```

Kalau aplikasinya berhenti saat baru dinyalakan, output terakhirnya ikut tampil di log itu, dengan awalan `[runtime]`. Ini juga berlaku di server yang tidak menyalakan pencarian log aplikasi, tempat `sakala logs` tanpa `--build` tidak bisa dipakai.

### Variabel

Variabel baru disimpan sebagai secret, kecuali memakai `--no-secret`. Mengganti nilai tidak mengubah jenisnya. Nilai yang ditulis di baris perintah tersimpan di history shell, jadi untuk secret pakai `KEY=-`: CLI bertanya tanpa menampilkan yang diketik, atau membaca stdin.

```bash
sakala env set toko-kopi DATABASE_PASSWORD=-
sakala env set toko-kopi TLS_KEY=- < kunci.pem
sakala redeploy toko-kopi     # perubahan variabel berlaku setelah deploy ulang
```

Kalau belum ada deployment yang berhasil, pakai `sakala deploy`: `redeploy` hanya mengulang versi yang sedang berjalan.

Server membuang spasi dan baris baru di ujung nilai.

## Pakai di CI

Simpan token sebagai secret CI, lalu berikan lewat `SAKALA_TOKEN`. Token itu dipakai langsung, tanpa `sakala login`.

```yaml
- run: sakala deploy toko-kopi
  env:
    SAKALA_TOKEN: ${{ secrets.SAKALA_TOKEN }}
```

Dengan `--json`, stdout berisi data API apa adanya, sesuai [kontrak Token API](https://github.com/gmedia/sakala-api/blob/main/docs/TOKEN_API.md). `deploy --json` mencetak deployment setelah selesai, dan `logs --follow --json` mencetak satu object per baris (NDJSON).

Satu field ditambahkan oleh CLI: bila deployment gagal, `deploy`, `redeploy`, dan `rollback` dengan `--json` menyertakan `app_output`. Isinya baris log terakhir dari aplikasi, berurutan dari yang terlama, dengan bentuk yang sama seperti `logs --build --json`. Array kosong berarti aplikasinya tidak mencetak apa pun atau belum sempat dinyalakan; `null` berarti log-nya tidak bisa dibaca, misalnya karena token tidak punya scope `logs:read`. Dengan `logs --build --follow --json`, baris aplikasi dicetak paling akhir; urutan aslinya ada di `sequence`.

Error ditulis ke stderr sebagai `{"error":{"code","message","http_status"}}`, kadang dengan `details`.

Kalau server tidak menjawab atau proxy terputus di tengah deployment, CLI menunggunya sampai 5 menit. Setelah itu ia berhenti dengan `code` `FOLLOW_INTERRUPTED`, dan `details` menyebut `deployment_id` serta `deployment_sequence`. Deployment-nya tetap berjalan, jadi periksa dulu sebelum men-deploy lagi.

| Kode keluar | Arti |
| --- | --- |
| 0 | Berhasil |
| 1 | Gagal, termasuk deployment yang gagal atau dibatalkan |
| 2 | Perintah atau pilihannya salah, atau konfirmasi rollback dijawab tidak |
| 3 | Belum login, atau token ditolak |
| 4 | Token atau peranmu tidak mengizinkan |
| 5 | Tidak ditemukan |
| 6 | Kena rate limit |

Perintah, pilihan, dan bentuk JSON masih bisa berubah sampai versi 1.0.

## Jaga tokennya

Perlakukan token seperti secret aplikasinya. API memang tidak pernah mengirim nilai secret ke token. Tetapi pemegang token dengan scope `variables:write` dan `deploy` bisa memengaruhi aplikasi yang berjalan dengan secret itu, misalnya dengan mengganti alamat layanan yang dihubunginya. Untuk CI yang hanya men-deploy, buat token tanpa `variables:write`. Kalau token bocor, cabut, lalu ganti juga secret project-nya.

Token juga tidak bisa mengatur variabel yang menentukan apa yang dijalankan, misalnya `RAILPACK_*` dan `NODE_OPTIONS`. Ubah yang seperti itu di Console.

CLI menyimpan token di file config yang hanya bisa dibaca akunmu:

| Sistem | Lokasi |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/sakala/config.json`, atau `~/.config/sakala/config.json` |
| macOS | `~/Library/Application Support/sakala/config.json` |
| Windows | `%AppData%\sakala\config.json` |

Token tersimpan tanpa enkripsi, sama seperti `gh` dan `aws` di mesin tanpa keychain. Selain itu:

- Token tidak pernah diterima sebagai argumen, karena argumen terlihat di daftar proses.
- Token hanya dikirim lewat HTTPS, kecuali ke `localhost`. Pengalihan (redirect) tidak diikuti.
- Token yang tersimpan hanya dikirim ke alamat tempat ia dipakai login.
- Karakter kontrol di log dan nama project dibuang sebelum dicetak, supaya isinya tidak bisa mengendalikan terminalmu. Yang dikecualikan hanya `env get` yang keluarannya dialihkan ke file atau program lain: nilainya persis.

## Beberapa workspace dan server sendiri

Satu token berlaku untuk satu workspace. Simpan masing-masing di profil sendiri:

```bash
sakala login --profile kampus
sakala projects --profile kampus
```

Untuk Sakala yang dipasang sendiri, sebut alamat API-nya saat login: `sakala login --profile server-ku --api-url https://api.contoh.id`. CLI memakai daftar sertifikat tepercaya milik sistem operasi, jadi CA internal yang sudah dipasang di sana ikut berlaku.

| Variabel lingkungan | Isi |
| --- | --- |
| `SAKALA_TOKEN` | Token; dipakai sebagai ganti profil tersimpan, dengan `SAKALA_API_URL` atau alamat bawaan |
| `SAKALA_API_URL` | Alamat API |
| `SAKALA_PROFILE` | Nama profil |
| `SAKALA_PROJECT` | Project bila tidak ditulis |
| `SAKALA_CONFIG_DIR` | Folder config |
| `NO_COLOR` | Mematikan warna |
| `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY` | Proxy HTTP atau SOCKS yang dipakai, dan pengecualiannya |

## Berkontribusi

Mulai dari [CONTRIBUTING.md](CONTRIBUTING.md). Kerentanan dilaporkan secara privat, lihat [SECURITY.md](SECURITY.md).

Sakala adalah project open-source yang didukung GMEDIA - PT Media Sarana Data sebagai founding sponsor dan infrastructure supporter. Lisensinya [Apache License 2.0](LICENSE).

## In English

Sakala CLI deploys, reads logs, rolls back, and manages variables of projects on [Sakala](https://sakala.dev), an open-source deployment platform from Indonesia. Its messages are in Indonesian; `--json` output and exit codes are language-neutral.

Download an archive from the [releases page](https://github.com/gmedia/sakala-cli/releases), check it against `SHA256SUMS`, and put `sakala` on your `PATH`. Create a token in the Console, then run `sakala login`, or set `SAKALA_TOKEN` in CI. `sakala deploy <project>` waits for the deployment and exits with 0 only when it succeeded.

Guard the token like your app's secrets. The API never returns secret values to a token, but a token with both `variables:write` and `deploy` can influence the running app that holds them.

The API this CLI uses is not open on Sakala yet, and there is no release so far.
