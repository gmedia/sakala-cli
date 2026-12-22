# Changelog

Semua perubahan penting pada project ini dicatat di sini. Format mengikuti [Keep a Changelog](https://keepachangelog.com/id-ID/1.1.0/) dan versinya [Semantic Versioning](https://semver.org/lang/id/). Sampai 1.0, perintah, pilihan, dan bentuk JSON masih bisa berubah di versi minor.

## [Unreleased]

### Added

- Versi pertama CLI `sakala` untuk Token API (`/api/token/v1`): `login`, `logout`, `whoami`, `projects`, `status`, `deploy`, `redeploy`, `deployments`, `rollback`, `logs`, `env list|get|set|unset`, `version`, dan `completion`.
- `deploy`, `redeploy`, dan `rollback` mengikuti deployment sampai selesai, dengan kode keluar 0 hanya bila berhasil.
- `--json` mencetak data API apa adanya, dan `logs --follow --json` mencetak NDJSON.
- Profil tersimpan untuk beberapa workspace atau server, dan `SAKALA_TOKEN` untuk CI.
