use url::Url;

use crate::{Error, Result};

/// One hosted app: its window label, the storage paths it may write and the services it may call.
#[derive(Debug, Clone)]
pub struct AppScope {
    pub label: &'static str,
    pub write_prefixes: &'static [&'static str],
    /// Base URLs from the app's config (homegate); `service_fetch` reaches only their origins.
    pub service_origins: &'static [&'static str],
}

impl AppScope {
    /// `path` is the absolute storage path of an owned URL, such as `/pub/pubky.app/posts/0001`.
    pub fn check_write(&self, path: &str) -> Result<()> {
        // A `..` segment could climb out of an allowed prefix.
        let climbs = path.split('/').any(|segment| segment == "..");
        if !climbs && self.write_prefixes.iter().any(|prefix| path.starts_with(prefix)) {
            Ok(())
        } else {
            Err(Error::OutOfScope(self.label.to_string(), path.to_string()))
        }
    }

    pub fn check_service(&self, url: &Url) -> Result<()> {
        let allowed = self
            .service_origins
            .iter()
            .filter_map(|base| Url::parse(base).ok())
            .any(|base| base.scheme() == "https" && base.origin() == url.origin());
        if allowed {
            Ok(())
        } else {
            Err(Error::OutOfScope(self.label.to_string(), url.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOCIAL: AppScope = AppScope {
        label: "social",
        write_prefixes: &["/pub/pubky.app/"],
        service_origins: &["https://homegate.example.org/api/"],
    };

    #[test]
    fn writes_inside_the_prefix_only() {
        assert!(SOCIAL.check_write("/pub/pubky.app/posts/1").is_ok());
        assert!(SOCIAL.check_write("/pub/market/listing").is_err());
        assert!(SOCIAL.check_write("/pub/pubky.app/../market/x").is_err());
    }

    #[test]
    fn services_by_origin_only() {
        let check = |url: &str| SOCIAL.check_service(&Url::parse(url).unwrap());
        assert!(check("https://homegate.example.org/sms/send").is_ok());
        assert!(check("https://homegate.example.org:443/x").is_ok());
        assert!(check("http://homegate.example.org/x").is_err());
        assert!(check("https://homegate.example.org:8443/x").is_err());
        assert!(check("https://evil.example.org/x").is_err());
        assert!(check("https://homegate.example.org.evil.org/x").is_err());
    }
}
