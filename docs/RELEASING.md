# Merilis

Rilis dibuat oleh workflow `release` saat maintainer mendorong tag `vX.Y.Z`. Workflow menjalankan seluruh CI dan `cargo audit`, membangun kelima arsip, menulis `SHA256SUMS`, membuat attestation, lalu menerbitkan GitHub Release.

1. Buat PR rilis `chore(release): prepare vX.Y.Z` yang mengubah `version` di `Cargo.toml`, menjalankan `cargo check` supaya `Cargo.lock` ikut, dan memindahkan isi `[Unreleased]` di `CHANGELOG.md` ke `## [X.Y.Z] - YYYY-MM-DD`. Untuk 0.1.0 versinya sudah benar. Hapus juga catatan "Belum dirilis" di `README.md` pada rilis pertama.
2. Setelah PR di-merge dan CI `main` hijau, buat tag di commit itu:

   ```bash
   git fetch origin
   git tag -a vX.Y.Z -m "vX.Y.Z" origin/main
   git push origin vX.Y.Z
   ```

3. Tunggu workflow `release`. Ia berhenti sebelum menerbitkan apa pun bila tag tidak berada di `main`, bila tag, `Cargo.toml`, dan `CHANGELOG.md` tidak sepakat, atau bila ada test yang gagal.
4. Periksa hasilnya seperti pengguna, di folder kosong:

   ```bash
   gh release download vX.Y.Z --repo gmedia/sakala-cli
   sha256sum --check --strict SHA256SUMS
   for file in sakala_*; do gh attestation verify "$file" --repo gmedia/sakala-cli; done
   ```

Tag yang sudah terbit tidak dipindahkan. Kalau ada yang salah, rilis versi patch berikutnya.
