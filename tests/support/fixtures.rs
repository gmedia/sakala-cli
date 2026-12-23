//! Objects as the API sends them, checked against the contract whenever a test
//! serves them.

use serde_json::{Value, json};

pub const PROJECT: &str = "0193a9c2-5d1e-7a40-9c11-2f6a8b3e4d51";
pub const WORKSPACE: &str = "0193a9c2-1b7e-7c3d-9a40-5e1f2b3c4d5e";

/// The ID of the project's deployment number `sequence`.
pub fn deployment_id(sequence: i64) -> String {
    format!("0193a9c2-6e2f-7b51-8d22-{sequence:012}")
}

pub fn commit(sequence: i64) -> String {
    format!("{sequence:07x}{}", "c".repeat(33))
}

pub fn project_path(rest: &str) -> String {
    format!("/projects/{PROJECT}{rest}")
}

pub fn deployment_path(sequence: i64, rest: &str) -> String {
    project_path(&format!("/deployments/{}{rest}", deployment_id(sequence)))
}

/// `base` with the fields of `changes` replaced or added.
pub fn with(mut base: Value, changes: Value) -> Value {
    for (key, value) in changes.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

pub fn current_token() -> Value {
    json!({
        "id": 42,
        "name": "Laptop Rina",
        "scopes": ["projects:read", "logs:read", "deploy"],
        "inactive_scopes": [],
        "workspace": {
            "id": WORKSPACE, "name": "Toko Kopi", "slug": "toko-kopi", "role": "member"
        },
        "user": { "id": 7, "username": "rina", "name": "Rina" },
        "expires_at": "2027-01-21T03:00:00+00:00",
        "created_at": "2026-12-22T03:00:00+00:00"
    })
}

fn latest_deployment(sequence: i64) -> Value {
    json!({
        "id": deployment_id(sequence),
        "sequence": sequence,
        "status": "succeeded",
        "branch": "main",
        "commit_sha": commit(sequence),
        "commit_message": "Tambah menu kopi susu",
        "created_at": "2026-12-22T03:00:00+00:00",
        "finished_at": "2026-12-22T03:01:00+00:00"
    })
}

pub fn listed_project() -> Value {
    json!({
        "id": PROJECT,
        "name": "Toko Kopi",
        "slug": "toko-kopi",
        "repository_full_name": "rina/toko-kopi",
        "repository_source": "github_installation",
        "github_installation_id": "0193a9c2-0000-7000-8000-000000000001",
        "github_repository_id": 991,
        "branch": "main",
        "thumbnail_url": null,
        "public_url": "https://toko-kopi.sakala.example",
        "runtime_status": "running",
        "suspension": null,
        "latest_deployment": latest_deployment(12),
        "stack": null,
        "last_deployed_at": "2026-12-22T03:01:00+00:00",
        "databases": [],
        "buckets": [],
        "workspace": {
            "id": WORKSPACE, "name": "Toko Kopi", "slug": "toko-kopi", "type": "team"
        },
        "created_at": "2026-12-01T03:00:00+00:00"
    })
}

/// Deployment 12 is live.
pub fn project() -> Value {
    json!({
        "id": PROJECT,
        "name": "Toko Kopi",
        "slug": "toko-kopi",
        "repository_provider": "github",
        "thumbnail_url": null,
        "repository_url": "https://github.com/rina/toko-kopi",
        "repository_full_name": "rina/toko-kopi",
        "repository_source": "github_installation",
        "github_installation_id": "0193a9c2-0000-7000-8000-000000000001",
        "github_repository_id": 991,
        "branch": "main",
        "default_domain": "toko-kopi.sakala.example",
        "public_url": "https://toko-kopi.sakala.example",
        "status": "active",
        "runtime_status": "running",
        "suspension": null,
        "detected_port": 3000,
        "configured_port": null,
        "effective_port": 3000,
        "serving_port": 3000,
        "replicas": 1,
        "max_replicas": 1,
        "serving_replicas": 1,
        "replicas_ready": 1,
        "serving_mode": "container",
        "region": null,
        "build_command": null,
        "start_command": null,
        "release_command": null,
        "root_directory": null,
        "auto_deploy": true,
        "auto_deploy_pause": null,
        "restart": null,
        "redeploy_required": false,
        "pending_changes": null,
        "active_deployment_id": deployment_id(12),
        "latest_deployment": latest_deployment(12),
        "preview_status": "ready",
        "inspection": null,
        "stack": null,
        "inspection_error_code": null,
        "variable_changes": {
            "requires_build": false,
            "reason": null,
            "build_time_prefixes": [],
            "build_time_keys": []
        },
        "last_deployed_at": "2026-12-22T03:01:00+00:00",
        "databases": [],
        "buckets": [],
        "workspace": {
            "id": WORKSPACE, "name": "Toko Kopi", "slug": "toko-kopi", "type": "team"
        },
        "created_at": "2026-12-01T03:00:00+00:00",
        "updated_at": "2026-12-22T03:01:00+00:00"
    })
}

/// A finished deployment that can be rolled back to; not the live one.
pub fn deployment(sequence: i64) -> Value {
    json!({
        "id": deployment_id(sequence),
        "project_id": PROJECT,
        "sequence": sequence,
        "branch": "main",
        "status": "succeeded",
        "trigger": "webhook",
        "triggered_by": { "kind": "github_push", "name": "rina", "user_id": null },
        "rollback": null,
        "rollback_target": { "image_expected": true },
        "commit_sha": commit(sequence),
        "commit_message": "Tambah menu kopi susu",
        "image_reference": null,
        "build": {
            "mode": "built",
            "image_source_deployment_id": null,
            "image_source_sequence": null,
            "fallback_reason": null
        },
        "requested_resources": null,
        "effective_resources": null,
        "applied_resources": null,
        "finalization_deferred": false,
        "finalization_deferred_reason": null,
        "agent_node_id": null,
        "is_active": false,
        "cancel_requested_at": null,
        "queue_state": null,
        "queue_position": null,
        "started_at": "2026-12-22T03:00:05+00:00",
        "finished_at": "2026-12-22T03:01:00+00:00",
        "cancelled_at": null,
        "failure_code": null,
        "failure_summary": null,
        "failure": null,
        "created_at": "2026-12-22T03:00:00+00:00",
        "updated_at": "2026-12-22T03:01:00+00:00"
    })
}

pub fn live_deployment(sequence: i64) -> Value {
    with(
        deployment(sequence),
        json!({ "is_active": true, "rollback_target": null }),
    )
}

pub fn running_deployment(sequence: i64, status: &str) -> Value {
    with(
        deployment(sequence),
        json!({
            "status": status,
            "trigger": "manual",
            "triggered_by": { "kind": "user", "name": "Rina", "user_id": 7 },
            "rollback_target": null,
            "finished_at": null
        }),
    )
}

pub fn failed_deployment(sequence: i64) -> Value {
    with(
        running_deployment(sequence, "failed"),
        json!({
            "finished_at": "2026-12-22T03:02:00+00:00",
            "failure_code": "BUILD_FAILED",
            "failure_summary": "Build gagal.",
            "failure": {
                "code": "BUILD_FAILED",
                "category": "build",
                "summary": "Build gagal.",
                "recovery_hint": "Periksa log build, perbaiki, lalu deploy lagi.",
                "user_fixable": true,
                "detail": "npm run build keluar dengan kode 1",
                "stage": "building"
            }
        }),
    )
}

/// The app stopped right after its container started.
pub fn crashed_deployment(sequence: i64) -> Value {
    with(
        failed_deployment(sequence),
        json!({
            "failure_code": "runtime_app_crashed",
            "failure_summary": "Aplikasi berhenti sendiri sesaat setelah dijalankan.",
            "failure": {
                "code": "runtime_app_crashed",
                "category": "start",
                "summary": "Aplikasi berhenti sendiri sesaat setelah dijalankan.",
                "recovery_hint": "Buka log deployment untuk melihat pesan terakhir sebelum \
                                  aplikasi berhenti.",
                "user_fixable": true,
                "detail": "container exited with code 1",
                "stage": "health_checking"
            }
        }),
    )
}

/// The project after its first deployment, `sequence`, failed: nothing is live.
pub fn project_without_a_live_deployment(sequence: i64) -> Value {
    with(
        project(),
        json!({
            "runtime_status": "failed",
            "active_deployment_id": null,
            "last_deployed_at": null,
            "latest_deployment": with(latest_deployment(sequence), json!({ "status": "failed" }))
        }),
    )
}

/// The log of a deployment whose app crashed at startup, oldest first, as the
/// agent reports it.
pub fn crash_log() -> Vec<Value> {
    vec![
        build_line(1, "npm run build"),
        build_line(2, "[docker-run] 9df2c95e14a3"),
        with(
            build_line(
                3,
                "Last application output before the failed start was removed:",
            ),
            json!({ "stream": "system" }),
        ),
        with(
            build_line(4, "[runtime] Error: DATABASE_URL belum diisi"),
            json!({ "stream": "stderr" }),
        ),
        with(
            build_line(5, "Deployment failed."),
            json!({ "stream": "system" }),
        ),
    ]
}

/// The lines of [`crash_log`] that `source=build` leaves out.
pub fn crash_reason() -> Value {
    crash_log().remove(3)
}

/// A numbered page, as Laravel paginates.
pub fn page(items: Vec<Value>, current: u64, last: u64) -> Value {
    json!({
        "data": items,
        "links": { "first": null, "last": null, "prev": null, "next": null },
        "meta": {
            "current_page": current, "from": null, "last_page": last, "links": [],
            "path": null, "per_page": 6, "to": null, "total": 0
        }
    })
}

pub fn cursor_page(items: Vec<Value>, next_cursor: Option<&str>) -> Value {
    json!({
        "data": items,
        "links": { "first": null, "last": null, "prev": null, "next": null },
        "meta": {
            "path": null, "per_page": 200, "next_cursor": next_cursor, "prev_cursor": null
        }
    })
}

pub fn build_line(sequence: i64, message: &str) -> Value {
    json!({
        "sequence": sequence, "stream": "stdout", "process": null, "message": message,
        "recorded_at": "2026-12-22T03:00:31.000000Z"
    })
}

pub fn event(sequence: i64, message: &str) -> Value {
    json!({
        "sequence": sequence, "level": "info", "type": "deployment.stage", "message": message,
        "metadata": null, "occurred_at": "2026-12-22T03:00:31+00:00"
    })
}

pub fn runtime_line(id: i64, recorded_at: &str, message: &str) -> Value {
    json!({
        "id": id, "deployment_id": deployment_id(12), "deployment_sequence": 12, "sequence": id,
        "stream": "stdout", "process": null, "message": message, "recorded_at": recorded_at
    })
}

/// Newest first, as the search answers.
pub fn runtime_page(lines: Vec<Value>, next_cursor: Option<&str>, until: &str) -> Value {
    json!({
        "data": lines,
        "meta": {
            "per_page": 100, "next_cursor": next_cursor,
            "window": { "since": "2026-12-21T03:10:00.000000Z", "until": until },
            "retention_days": 7,
            "today": {
                "day": "2026-12-22", "limit_bytes": 4194304, "used_bytes": 120394,
                "dropped_lines": 0
            }
        }
    })
}

pub fn variable(id: i64, key: &str, value: &str) -> Value {
    json!({
        "id": id, "key": key, "is_secret": false, "value": value,
        "created_at": "2026-12-21T09:15:00+00:00"
    })
}

pub fn secret(id: i64, key: &str) -> Value {
    json!({
        "id": id, "key": key, "is_secret": true, "created_at": "2026-12-22T03:00:00+00:00"
    })
}
