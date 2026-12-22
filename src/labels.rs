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
