use axum::http::{HeaderMap, header};
use std::collections::HashSet;

pub struct TrustedOrigins {
    allowed: HashSet<String>,
    secure: bool,
}

impl TrustedOrigins {
    pub fn new(primary: &str, extra: &str, private: bool) -> anyhow::Result<Self> {
        anyhow::ensure!(
            !private || (primary == "http://127.0.0.1:18920" && extra.is_empty()),
            "private deployment requires the single loopback origin"
        );
        let secure = primary.starts_with("https://");
        let mut allowed = HashSet::new();
        let additional = extra
            .split(',')
            .filter(|_| !extra.is_empty())
            .map(str::trim);
        for origin in std::iter::once(primary).chain(additional) {
            let url = reqwest::Url::parse(origin)?;
            anyhow::ensure!(
                url.origin().ascii_serialization() == origin
                    && !origin.contains('*')
                    && if secure {
                        url.scheme() == "https"
                    } else {
                        url.scheme() == "http"
                            && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
                    },
                "expected a canonical HTTPS origin, or HTTP loopback for local development"
            );
            allowed.insert(origin.to_owned());
        }
        Ok(Self { allowed, secure })
    }

    pub fn secure(&self) -> bool {
        self.secure
    }

    pub fn allows(&self, headers: &HeaderMap) -> bool {
        let mut values = headers.get_all(header::ORIGIN).iter();
        let Some(origin) = values.next().and_then(|v| v.to_str().ok()) else {
            return false;
        };
        values.next().is_none() && self.allowed.contains(origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: &str = "https://cinema.example.com:8920";
    const SECONDARY: &str = "https://www.cinema.example.com";

    #[test]
    fn requires_one_exact_origin() {
        let original = TrustedOrigins::new(PRIMARY, "", false).unwrap();
        let origins = TrustedOrigins::new(PRIMARY, SECONDARY, false).unwrap();
        assert!(origins.secure());
        let mut headers = HeaderMap::new();
        assert!(!origins.allows(&headers));
        for invalid in [
            "null",
            "https://www.cinema.example.com:8443",
            "https://www.cinema.example.com.evil.test",
        ] {
            headers.insert(header::ORIGIN, invalid.parse().unwrap());
            assert!(!origins.allows(&headers));
        }
        headers.insert(header::ORIGIN, PRIMARY.parse().unwrap());
        assert!(original.allows(&headers) && origins.allows(&headers));
        headers.insert(header::ORIGIN, SECONDARY.parse().unwrap());
        assert!(!original.allows(&headers) && origins.allows(&headers));
        headers.append(header::ORIGIN, PRIMARY.parse().unwrap());
        assert!(!origins.allows(&headers));
    }

    #[test]
    fn rejects_invalid_configuration() {
        for extra in [
            "*",
            "https://*.example.com",
            "http://example.com",
            "http://localhost",
            "https://example.com/",
            "https://user@example.com",
            "https://example.com,",
        ] {
            assert!(TrustedOrigins::new(PRIMARY, extra, false).is_err());
        }
        let local = "http://127.0.0.1:18920";
        assert!(!TrustedOrigins::new(local, "", true).unwrap().secure());
        assert!(TrustedOrigins::new(local, "http://localhost", true).is_err());
        assert!(TrustedOrigins::new(PRIMARY, "", true).is_err());
    }
}
