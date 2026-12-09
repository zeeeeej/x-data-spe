//! Wire paths are portable relative paths, never operating-system paths.
pub fn components(path: &str) -> Result<Vec<&str>, &'static str> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    if path.starts_with('/') || path.contains(['\\', ':', '\0']) {
        return Err("absolute paths and platform separators are forbidden");
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == ".." || p.starts_with(".x-dota-spe-"))
    {
        return Err("invalid or reserved path component");
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_portable_unicode_paths() {
        assert_eq!(
            components("资料/hello world.txt").unwrap(),
            vec!["资料", "hello world.txt"]
        );
        assert!(components("").unwrap().is_empty());
    }

    #[test]
    fn rejects_escape_and_ambiguous_paths() {
        for path in [
            "../secret",
            "/etc/passwd",
            "a/../../b",
            "C:/Windows",
            "a\\b",
            "a//b",
            "a/",
            "./x",
            "a/./x",
            "a\0b",
            ".x-dota-spe-part",
        ] {
            assert!(components(path).is_err(), "accepted {path:?}");
        }
    }
}
