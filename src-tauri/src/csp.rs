//! Hashes of a page's inline scripts, for its Content-Security-Policy. Shared by the build script, which hashes the
//! exports, and the tests, which check what is served.

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

/// `'sha256-…'` for each inline script with a body, in document order. Next writes tags in lower case.
pub fn inline_script_hashes(html: &str) -> Vec<String> {
    let mut hashes = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after = &rest[start + "<script".len()..];
        let Some(tag_end) = after.find('>') else { break };
        let tag = &after[..tag_end];
        let content = &after[tag_end + 1..];
        let Some(close) = content.find("</script") else { break };
        let body = &content[..close];
        // `<scripts>` or the like is another element.
        let is_script = tag.is_empty() || tag.starts_with(|c: char| c.is_ascii_whitespace());
        let external = tag
            .split_ascii_whitespace()
            .any(|attribute| attribute.starts_with("src="));
        if is_script && !external && !body.is_empty() {
            hashes.push(format!("'sha256-{}'", STANDARD.encode(Sha256::digest(body.as_bytes()))));
        }
        rest = &content[close..];
    }
    hashes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_scripts_only() {
        let html = r#"<html><head><script src="/_next/a.js" async=""></script><script>alert(1)</script>
            <scripts>not one</scripts><script id="x">self.__next_f.push([1])</script><script></script></head></html>"#;
        assert_eq!(
            inline_script_hashes(html),
            vec![
                "'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI='",
                "'sha256-F8A7wEM/CBx+3vieKcubbMfWdgsy54B5PdWeRfp3zYU='",
            ]
        );
    }
}
