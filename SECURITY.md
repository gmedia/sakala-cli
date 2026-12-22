# Security Policy

## Melaporkan kerentanan

Jangan membuka issue publik. Laporkan lewat [formulir pelaporan privat](https://github.com/gmedia/sakala-cli/security/advisories/new) repository ini. Bila formulir itu belum tersedia, pakai [formulir milik sakala-agent](https://github.com/gmedia/sakala-agent/security/advisories/new) dan sebut bahwa laporannya tentang CLI; maintainer-nya sama. Sertakan dampak dan langkah reproduksi, tanpa token atau secret sungguhan.

Perbaikan keamanan diberikan untuk rilis terbaru.

## Kalau tokenmu bocor

Cabut di Console (Pengaturan, tab token API), atau jalankan `sakala logout --revoke` di komputer yang menyimpannya. Token yang dicabut langsung ditolak server. Bila token itu punya scope `variables:write` dan `deploy`, periksa juga riwayat deployment dan variabel project, dan ganti secret aplikasinya.

## Yang dijaga CLI

- Token diterima dari prompt tersembunyi, stdin, atau `SAKALA_TOKEN`, tidak pernah dari argumen.
- File config bermode 0600 di folder 0700 (di Windows, ACL folder `%AppData%`), dan ditulis utuh lewat rename. CLI memperingatkan bila akun lain bisa membukanya.
- Token hanya dikirim lewat HTTPS, atau HTTP ke `localhost` dan alamat loopback, tanpa lewat proxy untuk yang terakhir. Redirect tidak pernah diikuti.
- Token yang tersimpan hanya dikirim ke alamat tempat ia dipakai login, walaupun `--api-url` atau `SAKALA_API_URL` menyebut alamat lain.
- Token disamarkan di semua output, juga bila server mengirimkannya kembali.
- Escape sequence, karakter kontrol, dan penanda arah teks dibuang dari log, nama, dan pesan server sebelum tampil di terminal. Di `--json` karakter itu ditulis sebagai `\uXXXX`.

## Yang tidak dijaga

- Token tersimpan tanpa enkripsi. Program lain yang berjalan di akunmu bisa membacanya.
- API tidak pernah mengirim nilai secret ke token, tetapi token dengan `variables:write` dan `deploy` bisa memengaruhi aplikasi yang berjalan. Jaga token itu seperti secret aplikasinya.
- `sakala env get` yang keluarannya dialihkan mencetak nilai persis, tanpa dibersihkan.

## Rantai pasok

Action di CI dipin dengan SHA, dependency dipin di `Cargo.lock` dan diperiksa `cargo audit`, dan setiap arsip rilis punya checksum serta attestation asal build yang bisa diperiksa dengan `gh attestation verify`.
