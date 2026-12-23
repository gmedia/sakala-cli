//! One method per Token API operation the CLI uses.

use serde_json::{Map, Value, json};
use ureq::http::Method;

use super::client::{Client, Request};
use crate::error::{CliError, Exit, Result, code};

/// Page sizes: the contract's maximum per endpoint.
const PROJECTS_PER_PAGE: u32 = 50;
const DEPLOYMENTS_PER_PAGE: usize = 6;
const EVENTS_PER_PAGE: u32 = 10;
pub const LOG_LINES_PER_PAGE: usize = 200;

type Query = Vec<(&'static str, String)>;

/// One page of a cursor-paginated list.
pub struct CursorPage {
    pub items: Vec<Value>,
    pub next_cursor: Option<String>,
    pub meta: Value,
}

fn data(mut body: Value) -> Result<Value> {
    match body.get_mut("data") {
        Some(data) => Ok(data.take()),
        None => Err(malformed()),
    }
}

fn list(body: Value) -> Result<Vec<Value>> {
    match data(body)? {
        Value::Array(items) => Ok(items),
        _ => Err(malformed()),
    }
}

/// `reference` is a slug or an ID.
pub fn project_not_found(reference: &str) -> CliError {
    CliError::new(
        Exit::NotFound,
        code::PROJECT_NOT_FOUND,
        format!("Project `{reference}` tidak ada di workspace token ini."),
    )
    .hint("Lihat daftarnya dengan `sakala projects`.")
}

fn malformed() -> CliError {
    CliError::failure(code::UNEXPECTED_RESPONSE, "Jawaban API tidak lengkap.")
}

fn cursor_page(mut body: Value) -> Result<CursorPage> {
    let meta = body["meta"].take();
    let next_cursor = meta["next_cursor"].as_str().map(str::to_owned);
    Ok(CursorPage {
        items: list(body)?,
        next_cursor,
        meta,
    })
}

fn last_page(body: &Value) -> u64 {
    body["meta"]["last_page"].as_u64().unwrap_or(1)
}

impl Client<'_> {
    fn get(&self, segments: &[&str], query: Query) -> Result<Value> {
        self.call(&Request::new(Method::GET, segments).query(&query))
    }

    /// Sends a request; when it finds nothing because its project does not
    /// exist, the error says so.
    fn call(&self, request: &Request<'_>) -> Result<Value> {
        self.send(request).map_err(|error| {
            let ["projects", project, rest @ ..] = request.segments() else {
                return error;
            };
            if error.exit != Exit::NotFound || error.code.is_some() {
                return error;
            }
            let is_missing = rest.is_empty()
                || matches!(self.project(project), Err(error) if error.has_code(code::PROJECT_NOT_FOUND));
            if !is_missing {
                return error;
            }
            let mut missing = project_not_found(project);
            missing.http_status = error.http_status;
            missing
        })
    }

    pub fn current_token(&self) -> Result<Value> {
        data(self.get(&["token"], Vec::new())?)
    }

    pub fn revoke_token(&self) -> Result<()> {
        self.send(&Request::new(Method::DELETE, &["token"]))?;
        Ok(())
    }

    /// Every project of the token's workspace, newest first.
    pub fn projects(&self) -> Result<Vec<Value>> {
        let mut projects: Vec<Value> = Vec::new();
        let mut page = 1;
        loop {
            let query = vec![
                ("per_page", PROJECTS_PER_PAGE.to_string()),
                ("page", page.to_string()),
            ];
            let body = self.get(&["projects"], query)?;
            let last = last_page(&body);
            for project in list(body)? {
                // A project created meanwhile moves the last row to this page.
                if !projects.iter().any(|known| known["id"] == project["id"]) {
                    projects.push(project);
                }
            }
            if page >= last {
                return Ok(projects);
            }
            page += 1;
        }
    }

    pub fn project_id_by_slug(&self, slug: &str) -> Result<Option<String>> {
        let projects = list(self.get(&["projects"], vec![("slug", slug.to_owned())])?)?;
        Ok(projects
            .first()
            .and_then(|project| project["id"].as_str())
            .map(str::to_owned))
    }

    pub fn project(&self, project: &str) -> Result<Value> {
        data(self.get(&["projects", project], Vec::new())?)
    }

    /// Not found when the server has uptime turned off; the project itself was
    /// read before, so there is no need to look for it again.
    pub fn uptime(&self, project: &str) -> Result<Value> {
        let segments = ["projects", project, "uptime"];
        data(self.send(&Request::new(Method::GET, &segments))?)
    }

    /// Deployments newest first, page by page, until `visit` returns `false`.
    pub fn each_deployment(
        &self,
        project: &str,
        mut visit: impl FnMut(Value) -> Result<bool>,
    ) -> Result<()> {
        let mut page = 1;
        loop {
            let query = vec![
                ("per_page", DEPLOYMENTS_PER_PAGE.to_string()),
                ("page", page.to_string()),
            ];
            let body = self.get(&["projects", project, "deployments"], query)?;
            let last = last_page(&body);
            for deployment in list(body)? {
                if !visit(deployment)? {
                    return Ok(());
                }
            }
            if page >= last {
                return Ok(());
            }
            page += 1;
        }
    }

    pub fn deployment_by_sequence(&self, project: &str, sequence: i64) -> Result<Option<Value>> {
        let query = vec![("search", sequence.to_string())];
        let found = list(self.get(&["projects", project, "deployments"], query)?)?;
        Ok(found
            .into_iter()
            .find(|deployment| deployment["sequence"].as_i64() == Some(sequence)))
    }

    pub fn deployment(&self, project: &str, deployment: &str) -> Result<Value> {
        data(self.get(
            &["projects", project, "deployments", deployment],
            Vec::new(),
        )?)
    }

    pub fn deployment_events(
        &self,
        project: &str,
        deployment: &str,
        cursor: Option<&str>,
    ) -> Result<CursorPage> {
        let mut query = vec![("per_page", EVENTS_PER_PAGE.to_string())];
        query.extend(cursor.map(|cursor| ("cursor", cursor.to_owned())));
        cursor_page(self.get(
            &["projects", project, "deployments", deployment, "events"],
            query,
        )?)
    }

    pub fn deployment_logs(
        &self,
        project: &str,
        deployment: &str,
        filter: Query,
        cursor: Option<&str>,
    ) -> Result<CursorPage> {
        let mut query = filter;
        query.extend(cursor.map(|cursor| ("cursor", cursor.to_owned())));
        cursor_page(self.get(
            &["projects", project, "deployments", deployment, "logs"],
            query,
        )?)
    }

    pub fn runtime_logs(
        &self,
        project: &str,
        filter: Query,
        cursor: Option<&str>,
    ) -> Result<CursorPage> {
        let mut query = filter;
        query.extend(cursor.map(|cursor| ("cursor", cursor.to_owned())));
        cursor_page(self.get(&["projects", project, "runtime-logs"], query)?)
    }

    pub fn deploy(
        &self,
        project: &str,
        branch: &str,
        commit: Option<&str>,
        force_build: bool,
        idempotency_key: &str,
    ) -> Result<Value> {
        let mut body = Map::new();
        body.insert("branch".to_owned(), branch.into());
        if let Some(commit) = commit {
            body.insert("commit_sha".to_owned(), commit.into());
        }
        if force_build {
            body.insert("force_build".to_owned(), true.into());
        }
        data(
            self.call(
                &Request::new(Method::POST, &["projects", project, "deployments"])
                    .body(Value::Object(body))
                    .idempotency_key(idempotency_key),
            )?,
        )
    }

    pub fn rollback(
        &self,
        project: &str,
        deployment: &str,
        idempotency_key: &str,
    ) -> Result<Value> {
        let segments = ["projects", project, "deployments", deployment, "rollback"];
        data(self.call(&Request::new(Method::POST, &segments).idempotency_key(idempotency_key))?)
    }

    pub fn variables(&self, project: &str) -> Result<Vec<Value>> {
        list(self.get(&["projects", project, "environment-variables"], Vec::new())?)
    }

    pub fn create_variable(
        &self,
        project: &str,
        key: &str,
        value: &str,
        is_secret: Option<bool>,
    ) -> Result<Value> {
        let mut body = json!({ "key": key, "value": value });
        if let Some(is_secret) = is_secret {
            body["is_secret"] = is_secret.into();
        }
        let segments = ["projects", project, "environment-variables"];
        data(self.call(&Request::new(Method::POST, &segments).body(body))?)
    }

    pub fn update_variable(
        &self,
        project: &str,
        id: i64,
        value: &str,
        is_secret: Option<bool>,
    ) -> Result<Value> {
        let mut body = json!({ "value": value });
        if let Some(is_secret) = is_secret {
            body["is_secret"] = is_secret.into();
        }
        let id = id.to_string();
        let segments = ["projects", project, "environment-variables", &id];
        data(self.call(&Request::new(Method::PATCH, &segments).body(body))?)
    }

    pub fn delete_variable(&self, project: &str, id: i64) -> Result<()> {
        let id = id.to_string();
        let segments = ["projects", project, "environment-variables", &id];
        self.call(&Request::new(Method::DELETE, &segments))?;
        Ok(())
    }
}
