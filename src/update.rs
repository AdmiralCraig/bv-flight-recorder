//! Telling a newer release from the one that is running.

/// Where releases are published.
pub const RELEASES: &str = "https://github.com/AdmiralCraig/bv-flight-recorder/releases/latest";
/// The one address the recorder ever asks: the name of the latest release. Nothing is sent but the question.
pub const LATEST: &str = "https://api.github.com/repos/AdmiralCraig/bv-flight-recorder/releases/latest";

fn parts(version: &str) -> Option<[u32; 3]> {
    let mut out = [0; 3];
    let mut it = version.trim().trim_start_matches('v').split('.');
    for v in &mut out {
        *v = it.next()?.parse().ok()?;
    }
    it.next().is_none().then_some(out)
}

/// The latest release's tag out of GitHub's answer, when it is newer than `current`.
pub fn newer(answer: &str, current: &str) -> Option<String> {
    let tag = serde_json::from_str::<serde_json::Value>(answer).ok()?.get("tag_name")?.as_str()?.to_string();
    (parts(&tag)? > parts(current)?).then(|| tag.trim_start_matches('v').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_release_counts() {
        assert_eq!(newer(r#"{"tag_name":"v0.2.0"}"#, "0.1.9"), Some("0.2.0".into()));
        assert_eq!(newer(r#"{"tag_name":"v0.10.0"}"#, "0.9.0"), Some("0.10.0".into()));
        assert_eq!(newer(r#"{"tag_name":"v0.1.0"}"#, "0.1.0"), None);
        assert_eq!(newer(r#"{"tag_name":"v0.1.0"}"#, "0.2.0"), None);
        assert_eq!(newer(r#"{"tag_name":"nightly"}"#, "0.1.0"), None);
        assert_eq!(newer(r#"{"message":"Not Found"}"#, "0.1.0"), None);
        assert_eq!(newer("not json", "0.1.0"), None);
    }
}
