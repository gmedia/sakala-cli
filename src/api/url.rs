//! The API address, checked before a token is ever sent to it.

use std::fmt;

use url::{Host, Url};

use crate::error::{CliError, Result};

/// The hosted Sakala, for a CLI that was told nothing else.
pub const DEFAULT_API_URL: &str = "https://api.sakala.dev";
const API_PATH: [&str; 3] = ["api", "token", "v1"];

/// The origin (and optional path prefix) the Token API is served under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiUrl(Url);

impl ApiUrl {
    /// Accepts `https://` anywhere, and `http://` only on this machine: a token
    /// on plain HTTP can be read by everyone on the way.
    pub fn parse(raw: &str) -> Result<Self> {
        let mut url = Url::parse(raw.trim()).map_err(|_| {
            CliError::usage("Alamat API tidak valid. Contoh: https://api.sakala.dev")
        })?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(CliError::usage(
                "Alamat API tidak boleh berisi username atau password.",
            ));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(CliError::usage(
                "Alamat API tidak boleh berisi query (`?`) atau fragment (`#`).",
            ));
        }
        match url.scheme() {
            "https" => {}
            "http" if is_loopback(&url) => {}
            "http" => {
                return Err(CliError::usage(
                    "Alamat API harus memakai https://. Lewat http:// token bisa dibaca \
                     orang lain di jaringan; http:// hanya boleh untuk localhost.",
                ));
            }
            _ => return Err(CliError::usage("Alamat API harus memakai https://.")),
        }
        let path = url.path().trim_end_matches('/');
        let prefix = path
            .strip_suffix(&format!("/{}", API_PATH.join("/")))
            .unwrap_or(path)
            .to_owned();
        url.set_path(&prefix);
        Ok(Self(url))
    }

    pub fn is_plain_http(&self) -> bool {
        self.0.scheme() == "http"
    }

    /// The URL of one endpoint. Every segment is percent-encoded, so an ID can
    /// never reach another route.
    pub fn endpoint(&self, segments: &[&str], query: &[(&str, String)]) -> Url {
        let mut url = self.0.clone();
        url.path_segments_mut()
            .expect("http and https URLs have a path")
            .pop_if_empty()
            .extend(API_PATH)
            .extend(segments);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url
    }
}

impl fmt::Display for ApiUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.as_str().trim_end_matches('/'))
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain == "localhost",
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_endpoints_with_and_without_a_path_prefix() {
        for (raw, expected) in [
            (
                "https://api.sakala.dev",
                "https://api.sakala.dev/api/token/v1/token",
            ),
            (
                "https://api.sakala.dev/",
                "https://api.sakala.dev/api/token/v1/token",
            ),
            (
                "https://api.sakala.dev/api/token/v1/",
                "https://api.sakala.dev/api/token/v1/token",
            ),
            (
                "https://contoh.id/sakala",
                "https://contoh.id/sakala/api/token/v1/token",
            ),
            (
                "http://localhost:8000",
                "http://localhost:8000/api/token/v1/token",
            ),
        ] {
            let url = ApiUrl::parse(raw).unwrap();
            assert_eq!(url.endpoint(&["token"], &[]).as_str(), expected);
            assert_eq!(ApiUrl::parse(&url.to_string()).unwrap(), url);
        }
    }

    #[test]
    fn encodes_segments_and_query() {
        let url = ApiUrl::parse("https://a.example").unwrap();
        let endpoint = url.endpoint(&["projects", "../x?y#z"], &[("q", "a b&c=%".to_owned())]);
        assert_eq!(
            endpoint.as_str(),
            "https://a.example/api/token/v1/projects/..%2Fx%3Fy%23z?q=a+b%26c%3D%25"
        );
    }

    #[test]
    fn plain_http_only_reaches_this_machine() {
        for raw in [
            "http://localhost:8000",
            "http://127.0.0.1",
            "http://127.9.9.9:81",
            "http://[::1]:8000",
        ] {
            assert!(ApiUrl::parse(raw).unwrap().is_plain_http(), "{raw}");
        }
        for raw in [
            "http://api.sakala.dev",
            "http://10.0.0.1",
            "http://localhost.jahat.example",
            "http://127.0.0.1.jahat.example",
            "http://0.0.0.0",
            "http://[::ffff:8.8.8.8]",
        ] {
            assert!(ApiUrl::parse(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn rejects_addresses_that_hide_something() {
        for raw in [
            "",
            "api.sakala.dev",
            "ftp://api.sakala.dev",
            "file:///etc/passwd",
            "https://api.sakala.dev@jahat.example",
            "https://user:pass@api.sakala.dev",
            "https://api.sakala.dev?x=1",
            "https://api.sakala.dev#x",
        ] {
            assert!(ApiUrl::parse(raw).is_err(), "{raw}");
        }
    }
}
