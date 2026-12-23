//! Command-line arguments.

use std::error::Error as _;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Args, Command, CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

use crate::error::CliError;

pub const BINARY: &str = "sakala";

const HELP_TEMPLATE: &str = "\
{about-with-newline}
Pemakaian: {usage}

{all-args}{after-help}";

const ENVIRONMENT_HELP: &str = "\
Variabel lingkungan:
  SAKALA_TOKEN       Token untuk CI; dipakai sebagai ganti profil tersimpan
  SAKALA_API_URL     Alamat API, sama dengan --api-url
  SAKALA_PROFILE     Nama profil, sama dengan --profile
  SAKALA_PROJECT     Project bila argumen PROJECT tidak ditulis
  SAKALA_CONFIG_DIR  Folder config
  NO_COLOR           Matikan warna

Kode keluar: 0 berhasil, 1 gagal, 2 salah pemakaian, 3 token ditolak,
4 tidak diizinkan, 5 tidak ditemukan, 6 kena rate limit.";

#[derive(Debug, Parser)]
#[command(
    name = BINARY,
    about = "Deploy, log, rollback, dan variabel project Sakala dari terminal atau CI.",
    after_help = ENVIRONMENT_HELP,
    disable_version_flag = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Clone, Default, Args)]
#[command(next_help_heading = "Opsi umum")]
pub struct GlobalArgs {
    /// Cetak data API apa adanya sebagai JSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Profil tersimpan yang dipakai
    #[arg(long, global = true, value_name = "NAMA")]
    pub profile: Option<String>,

    /// Alamat API Sakala
    #[arg(long, global = true, value_name = "URL")]
    pub api_url: Option<String>,

    /// Hanya cetak hasil, tanpa keterangan
    #[arg(long, short, global = true)]
    pub quiet: bool,

    /// Jangan pakai warna
    #[arg(long, global = true)]
    pub no_color: bool,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Simpan token dari Console sebagai profil
    Login(LoginArgs),
    /// Hapus profil dari komputer ini
    Logout(LogoutArgs),
    /// Tampilkan akun, workspace, dan izin token
    Whoami,
    /// Daftar project di workspace token
    Projects,
    /// Keadaan project: runtime, deployment, dan uptime
    Status(ProjectArgs),
    /// Deploy branch project
    Deploy(DeployArgs),
    /// Deploy ulang commit yang sedang berjalan
    Redeploy(RedeployArgs),
    /// Riwayat deployment
    Deployments(DeploymentsArgs),
    /// Kembali ke deployment sebelumnya
    Rollback(RollbackArgs),
    /// Log aplikasi, atau log build dengan --build
    Logs(LogsArgs),
    /// Variabel project
    #[command(subcommand)]
    Env(EnvCommands),
    /// Tampilkan versi CLI
    Version,
    /// Cetak skrip completion untuk shell
    Completion(CompletionArgs),
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    /// Baca token dari stdin tanpa bertanya
    #[arg(long)]
    pub with_token: bool,
}

#[derive(Debug, Args)]
pub struct LogoutArgs {
    /// Cabut juga tokennya di server
    #[arg(long)]
    pub revoke: bool,
}

#[derive(Debug, Args)]
pub struct ProjectArgs {
    /// Slug atau ID project
    pub project: Option<String>,
}

#[derive(Debug, Args)]
pub struct FollowArgs {
    /// Jangan tunggu sampai selesai
    #[arg(long)]
    pub no_follow: bool,
}

#[derive(Debug, Args)]
pub struct DeployArgs {
    #[command(flatten)]
    pub project: ProjectArgs,

    /// Deploy commit ini, bukan ujung branch (7 sampai 40 heksadesimal)
    #[arg(long, value_name = "SHA", value_parser = parse_commit)]
    pub commit: Option<String>,

    /// Selalu build ulang walaupun image lama bisa dipakai
    #[arg(long)]
    pub force_build: bool,

    #[command(flatten)]
    pub follow: FollowArgs,
}

#[derive(Debug, Args)]
pub struct RedeployArgs {
    #[command(flatten)]
    pub project: ProjectArgs,

    /// Selalu build ulang walaupun image lama bisa dipakai
    #[arg(long)]
    pub force_build: bool,

    #[command(flatten)]
    pub follow: FollowArgs,
}

#[derive(Debug, Args)]
pub struct DeploymentsArgs {
    #[command(flatten)]
    pub project: ProjectArgs,

    /// Jumlah deployment terbaru yang ditampilkan
    #[arg(long, short = 'n', value_name = "JUMLAH", default_value_t = 10, value_parser = parse_count::<100>)]
    pub limit: u16,
}

#[derive(Debug, Args)]
pub struct RollbackArgs {
    #[command(flatten)]
    pub project: ProjectArgs,

    /// Nomor atau ID deployment tujuan; tanpa ini, deployment berhasil sebelumnya
    pub deployment: Option<String>,

    /// Jangan minta konfirmasi
    #[arg(long, short)]
    pub yes: bool,

    #[command(flatten)]
    pub follow: FollowArgs,
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    #[command(flatten)]
    pub project: ProjectArgs,

    /// Tampilkan log build; bila deployment gagal, juga output terakhir aplikasi
    #[arg(long)]
    pub build: bool,

    /// Nomor atau ID deployment; untuk --build, tanpa ini deployment terbaru
    #[arg(long, value_name = "NOMOR")]
    pub deployment: Option<String>,

    /// Ikuti baris baru sampai dihentikan, atau sampai build selesai
    #[arg(long, short)]
    pub follow: bool,

    /// Mulai dari waktu ini: 30m, 1h, 2d, atau waktu ISO 8601
    #[arg(long, value_name = "WAKTU", conflicts_with = "build")]
    pub since: Option<String>,

    /// Hanya baris yang memuat teks ini
    #[arg(long, value_name = "TEKS", conflicts_with = "build")]
    pub search: Option<String>,

    /// Hanya baris satu proses: web, nama worker, atau job
    #[arg(long, value_name = "NAMA")]
    pub process: Option<String>,

    /// Hanya baris stream ini
    #[arg(long, value_name = "STREAM", conflicts_with = "build")]
    pub stream: Option<LogStream>,

    /// Jumlah baris terbaru yang ditampilkan
    #[arg(long, short = 'n', value_name = "JUMLAH", value_parser = parse_count::<5000>)]
    pub limit: Option<u16>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}

impl LogStream {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum EnvCommands {
    /// Daftar variabel; nilai secret tidak pernah ditampilkan
    List(ProjectArgs),
    /// Cetak nilai satu variabel yang bukan secret
    Get(EnvKeyArgs),
    /// Buat atau ganti variabel
    Set(EnvSetArgs),
    /// Hapus variabel
    Unset(EnvKeyArgs),
}

/// `[PROJECT] KEY`. With one argument it is the key, and `SAKALA_PROJECT` names
/// the project.
#[derive(Debug, Args)]
#[command(override_usage = "sakala env <PERINTAH> [OPSI] [PROJECT] <KEY>")]
pub struct EnvKeyArgs {
    /// Slug atau ID project; boleh dilewati bila SAKALA_PROJECT diisi
    #[arg(value_name = "PROJECT")]
    pub first: String,

    /// Nama variabel
    #[arg(value_name = "KEY")]
    pub second: Option<String>,
}

#[derive(Debug, Args)]
#[command(override_usage = "sakala env set [OPSI] [PROJECT] <KEY=VALUE>")]
pub struct EnvSetArgs {
    /// Slug atau ID project; boleh dilewati bila SAKALA_PROJECT diisi
    #[arg(value_name = "PROJECT")]
    pub first: String,

    /// Nama dan nilai; tulis KEY=- untuk membaca nilai dari stdin
    #[arg(value_name = "KEY=VALUE")]
    pub second: Option<String>,

    /// Simpan sebagai secret (bawaan untuk variabel baru)
    #[arg(long)]
    pub secret: bool,

    /// Simpan sebagai nilai yang bisa dibaca lagi
    #[arg(long, conflicts_with = "secret")]
    pub no_secret: bool,
}

#[derive(Debug, Args)]
pub struct CompletionArgs {
    /// Shell yang dipakai
    pub shell: Shell,
}

fn parse_commit(raw: &str) -> Result<String, String> {
    let commit = raw.to_ascii_lowercase();
    let valid = (7..=40).contains(&commit.len()) && commit.bytes().all(|b| b.is_ascii_hexdigit());
    if valid {
        Ok(commit)
    } else {
        Err("harus 7 sampai 40 karakter heksadesimal".to_owned())
    }
}

fn parse_count<const MAX: u16>(raw: &str) -> Result<u16, String> {
    raw.parse()
        .ok()
        .filter(|count| (1..=MAX).contains(count))
        .ok_or_else(|| format!("harus angka 1 sampai {MAX}"))
}

/// The command tree with Indonesian help throughout.
pub fn command() -> Command {
    // On the root only, next to the `version` command.
    let version = clap::Arg::new("version")
        .short('V')
        .long("version")
        .help("Tampilkan versi CLI")
        .help_heading("Opsi umum")
        .action(clap::ArgAction::Version);
    localize(
        Cli::command()
            .version(env!("CARGO_PKG_VERSION"))
            .arg(version),
    )
}

fn localize(command: Command) -> Command {
    let command = command
        .help_template(HELP_TEMPLATE)
        .subcommand_help_heading("Perintah")
        .subcommand_value_name("PERINTAH")
        .disable_help_flag(true)
        .disable_help_subcommand(true)
        .arg(
            clap::Arg::new("help")
                .short('h')
                .long("help")
                .help("Tampilkan bantuan")
                .help_heading("Opsi umum")
                .action(clap::ArgAction::Help),
        )
        .mut_args(|arg| {
            if arg.get_help_heading().is_some() {
                arg
            } else if arg.is_positional() {
                arg.help_heading("Argumen")
            } else {
                arg.help_heading("Opsi")
            }
        });
    command.mut_subcommands(localize)
}

/// clap has no setting for these words in the help it generates.
pub fn help_text(help: &clap::Error) -> String {
    help.to_string()
        .replace("[OPTIONS]", "[OPSI]")
        .replace("[default: ", "[bawaan: ")
        .replace("[possible values: ", "[pilihan: ")
}

/// clap's own messages are English; these say the same in Indonesian.
///
/// The output layer redacts anything shaped like a token, because people do
/// paste one as an argument.
pub fn usage_error(error: &clap::Error) -> CliError {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(", "),
        _ => String::new(),
    };
    let argument = context(ContextKind::InvalidArg);
    let message = match error.kind() {
        ErrorKind::UnknownArgument if argument.starts_with('-') => {
            format!("Opsi `{argument}` tidak dikenal.")
        }
        // Not quoted: it can be the rest of a secret with a space in it.
        ErrorKind::UnknownArgument => "Argumennya terlalu banyak.".to_owned(),
        ErrorKind::InvalidSubcommand => format!(
            "Perintah `{}` tidak dikenal.",
            context(ContextKind::InvalidSubcommand)
        ),
        ErrorKind::MissingSubcommand => "Perintahnya belum ditulis.".to_owned(),
        ErrorKind::MissingRequiredArgument => format!("Argumen belum lengkap: {argument}."),
        ErrorKind::ArgumentConflict => format!(
            "`{argument}` tidak bisa dipakai bersama `{}`.",
            context(ContextKind::PriorArg)
        ),
        // The reason is the text our own parser returned.
        ErrorKind::ValueValidation => format!(
            "Nilai `{}` untuk `{argument}` {}.",
            context(ContextKind::InvalidValue),
            error
                .source()
                .map_or_else(|| "tidak dikenal".to_owned(), ToString::to_string)
        ),
        ErrorKind::InvalidValue => {
            let allowed = context(ContextKind::ValidValue);
            let value = context(ContextKind::InvalidValue);
            if value.is_empty() {
                format!("`{argument}` butuh nilai.")
            } else {
                format!("Nilai `{value}` untuk `{argument}` harus salah satu dari: {allowed}.")
            }
        }
        ErrorKind::TooManyValues | ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            format!("Jumlah nilai untuk `{argument}` tidak sesuai.")
        }
        _ => "Argumen tidak bisa dibaca.".to_owned(),
    };
    CliError::usage(message).hint("Lihat `sakala --help` atau `sakala <perintah> --help`.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_tree_is_valid() {
        command().debug_assert();
    }

    #[test]
    fn commits_are_normalized_and_checked() {
        assert_eq!(parse_commit("ABCDEF1").unwrap(), "abcdef1");
        for raw in ["abc", "zzzzzzz", &"a".repeat(41)] {
            assert!(parse_commit(raw).is_err());
        }
    }
}
