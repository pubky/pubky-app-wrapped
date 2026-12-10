use crate::{Error, Result};

/// One hosted app: its window label and the storage paths it may write.
#[derive(Debug, Clone)]
pub struct AppScope {
    pub label: &'static str,
    pub write_prefixes: &'static [&'static str],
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOCIAL: AppScope = AppScope {
        label: "social",
        write_prefixes: &["/pub/pubky.app/"],
    };

    #[test]
    fn writes_inside_the_prefix_only() {
        assert!(SOCIAL.check_write("/pub/pubky.app/posts/1").is_ok());
        assert!(SOCIAL.check_write("/pub/market/listing").is_err());
        assert!(SOCIAL.check_write("/pub/pubky.app/../market/x").is_err());
    }
}
