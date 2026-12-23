//! Indonesian words for API enum values. A value this version does not know is
//! shown as the API sent it.

pub fn runtime_status(status: &str) -> &str {
    match status {
        "not_deployed" => "belum pernah deploy",
        "deploying" => "sedang deploy",
        "running" => "berjalan",
        "stopped" => "berhenti",
        "failed" => "gagal",
        "crashed" => "crash",
        "sleeping" => "tidur",
        other => other,
    }
}

pub fn deployment_status(status: &str) -> &str {
    match status {
        "queued" => "antre",
        "cloning" => "mengambil kode",
        "analyzing" => "menganalisis",
        "building" => "build",
        "deploying" => "menyalakan aplikasi",
        "routing" => "mengatur route",
        "health_checking" => "memeriksa aplikasi",
        "succeeded" => "berhasil",
        "failed" => "gagal",
        "cancelled" => "dibatalkan",
        other => other,
    }
}

pub fn queue_state(state: &str) -> &str {
    match state {
        "assigned" => "menunggu giliran",
        "waiting_for_node" => "menunggu node yang siap",
        "waiting_for_inspection" => "menunggu pemeriksaan repository",
        other => other,
    }
}

pub fn trigger(trigger: &str) -> &str {
    match trigger {
        "manual" => "manual",
        "redeploy" => "deploy ulang",
        "webhook" => "push",
        "system" => "sistem",
        "database_password_rotated" => "password database diganti",
        "database_ready" => "database siap",
        "bucket_key_rotated" => "kunci bucket diganti",
        "valkey_password_rotated" => "password Valkey diganti",
        other => other,
    }
}

pub fn uptime_status(status: &str) -> &str {
    match status {
        "unknown" => "belum cukup data",
        "up" => "menjawab",
        "down" => "tidak menjawab",
        "not_monitored" => "tidak dipantau",
        other => other,
    }
}

pub fn not_monitored_reason(reason: &str) -> &str {
    match reason {
        "sleeping" => "project tidur",
        "stopped" => "project berhenti",
        "deploying" => "sedang deploy",
        "suspended" => "project ditangguhkan",
        "static_files" => "situs statis",
        "node_unsupported" => "node belum mendukung",
        "no_recent_checks" => "belum ada pemeriksaan baru",
        other => other,
    }
}

pub fn role(role: &str) -> &str {
    match role {
        "owner" => "pemilik",
        "member" => "anggota",
        "viewer" => "hanya melihat",
        other => other,
    }
}

/// How an event of a deployment is shown.
pub enum EventText {
    /// Its stage is already on screen as the status, or it is the agent's own
    /// bookkeeping.
    Covered,
    Known(&'static str),
    /// Shown as the API sent it.
    Unknown,
}

pub fn event(kind: &str) -> EventText {
    EventText::Known(match kind {
        "command.claimed"
        | "deployment.resources.resolved"
        | "deployment.timeouts.resolved"
        | "deployment.checkout.started"
        | "deployment.analysis.started"
        | "deployment.build.started"
        | "deployment.container.started"
        | "deployment.health.started"
        | "deployment.route.started"
        | "deployment.runtime.ready"
        | "deployment.queued"
        | "deployment.cloning"
        | "deployment.analyzing"
        | "deployment.building"
        | "deployment.deploying"
        | "deployment.routing"
        | "deployment.health_checking"
        | "deployment.succeeded"
        | "deployment.failed"
        | "deployment.cancelled" => return EventText::Covered,
        "deployment.image.reused" => "Memakai image deployment sebelumnya, tanpa build.",
        "deployment.image.reuse_skipped" => {
            "Image deployment sebelumnya tidak bisa dipakai lagi, jadi image dibuild ulang."
        }
        "deployment.images.retained" => {
            "Image lama belum bisa dihapus sekarang; nanti dihapus otomatis."
        }
        "deployment.workspace.detected" => {
            "Root directory adalah paket workspace JavaScript, jadi build dimulai dari root workspace."
        }
        "deployment.release.started" => "Menjalankan perintah rilis sebelum versi baru menyala.",
        "deployment.release.completed" => "Perintah rilis selesai.",
        "deployment.static_files.served" => "Disajikan sebagai file statis, tanpa container.",
        "deployment.static_files.skipped" => "Dijalankan sebagai container, bukan file statis.",
        "deployment.processes.ignored" => {
            "Daftar worker deployment ini tidak bisa dibaca; hanya proses web yang jalan."
        }
        _ => return EventText::Unknown,
    })
}

/// The API writes these into the log when it changes the status itself. Lines
/// of the build never look like this: the agent puts `[phase] ` before each.
pub fn is_status_sentence(message: &str) -> bool {
    matches!(
        message,
        "Deployment is queued."
            | "Cloning the repository."
            | "Analyzing the codebase."
            | "Building the application."
            | "Deploying the application."
            | "Configuring routing."
            | "Performing health checks."
            | "Deployment succeeded."
            | "Deployment failed."
            | "Deployment was cancelled."
    )
}
