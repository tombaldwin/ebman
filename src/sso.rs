use std::path::PathBuf;

/// Where the AWS CLI / SDK stash SSO session tokens. Each file is a JSON blob
/// with at least `accessToken` and `expiresAt` (ISO-8601 UTC). We don't care
/// which token belongs to which profile — for the "session expiring in N
/// minutes" header chip we just take the longest still-valid one and assume
/// that's roughly the one in use.
fn cache_dir() -> PathBuf {
    // Tests get a per-process directory of their own, as with ebman's
    // own config and cache: a test must never read the operator's SSO
    // tokens, and with its own directory a test can put tokens there
    // and read them back through the real function.
    #[cfg(test)]
    {
        crate::util::test_or_home(".aws/sso/cache")
    }
    #[cfg(not(test))]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        home.join(".aws").join("sso").join("cache")
    }
}

/// Latest still-valid `expiresAt` across the SSO cache, or `None` if there are
/// no unexpired tokens (or the cache directory doesn't exist).
pub(crate) fn latest_session_expiry() -> Option<jiff::Timestamp> {
    let dir = cache_dir();
    let entries = std::fs::read_dir(&dir).ok()?;
    let now = jiff::Timestamp::now();
    let mut best: Option<jiff::Timestamp> = None;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !is_access_token_blob(&text) {
            continue;
        }
        let Some(at) = extract_expires_at(&text) else {
            continue;
        };
        if at <= now {
            continue;
        }
        if best.is_none_or(|b| at > b) {
            best = Some(at);
        }
    }
    best
}

/// The cache dir holds two blob kinds: access tokens (~8h lifetime,
/// has `"accessToken"`) and client registrations (~90 days, has
/// `"clientId"`/`"clientSecret"` — written by AWS CLI v2 into the
/// same dir). Only access tokens carry session expiry; a
/// registration blob's 90-day `expiresAt` would otherwise always win
/// the max and the expiry warning would never fire.
fn is_access_token_blob(text: &str) -> bool {
    text.contains("\"accessToken\"")
}

/// Minimal JSON-string extractor for `"expiresAt": "<RFC3339>"`. Avoids pulling
/// in a JSON dep for this one field; the SSO cache file is always a flat object.
fn extract_expires_at(text: &str) -> Option<jiff::Timestamp> {
    let key = "\"expiresAt\"";
    let i = text.find(key)?;
    let after = &text[i + key.len()..];
    let colon = after.find(':')?;
    let after = &after[colon + 1..];
    let q1 = after.find('"')?;
    let rest = &after[q1 + 1..];
    let q2 = rest.find('"')?;
    let value = &rest[..q2];
    value.parse::<jiff::Timestamp>().ok()
}

#[cfg(test)]
mod tests {
    use super::{extract_expires_at, is_access_token_blob};

    /// The header chip's expiry: the latest unexpired ACCESS token in
    /// the cache. The registration blob and the non-JSON file would win
    /// if their rules were dropped; the expired token only matters once
    /// it is all that is left, which is the second half.
    #[test]
    fn the_session_expiry_is_the_latest_live_access_token() {
        let dir = super::cache_dir();
        let write = |name: &str, body: &str| {
            std::fs::write(dir.join(name), body).expect("write a test token");
        };
        let token = |at: &str| format!(r#"{{"accessToken":"t","expiresAt":"{at}"}}"#);
        write("a-live.json", &token("2099-01-01T00:00:00Z"));
        write("b-later-live.json", &token("2099-06-01T00:00:00Z"));
        write("c-expired.json", &token("2001-01-01T00:00:00Z"));
        // Later than both live tokens, and not an access token.
        write(
            "d-registration.json",
            r#"{"clientId":"c","clientSecret":"s","expiresAt":"2099-12-01T00:00:00Z"}"#,
        );
        // Later still, and not a .json file.
        write("e-notes.txt", &token("2099-12-31T00:00:00Z"));
        assert_eq!(
            super::latest_session_expiry().map(crate::util::rfc3339),
            Some("2099-06-01T00:00:00+00:00".to_string())
        );

        // Every token expired: no session, not the expired one's time.
        for live in ["a-live.json", "b-later-live.json"] {
            std::fs::remove_file(dir.join(live)).expect("remove a test token");
        }
        assert_eq!(super::latest_session_expiry(), None);
    }

    #[test]
    fn registration_blobs_are_not_session_expiry() {
        // AWS CLI v2 writes ~90-day client-registration blobs into the
        // same cache dir; counting their expiresAt as session expiry
        // means the expiry warning never fires.
        let registration =
            r#"{"clientId":"abc","clientSecret":"xyz","expiresAt":"2030-06-01T00:00:00Z"}"#;
        assert!(!is_access_token_blob(registration));
        let token =
            r#"{"startUrl":"https://x","accessToken":"abc","expiresAt":"2030-01-02T03:04:05Z"}"#;
        assert!(is_access_token_blob(token));
    }

    #[test]
    fn extracts_iso_string() {
        let s =
            r#"{"startUrl":"https://x","accessToken":"abc","expiresAt":"2030-01-02T03:04:05Z"}"#;
        let at = extract_expires_at(s).unwrap();
        assert_eq!(crate::util::rfc3339(at), "2030-01-02T03:04:05+00:00");
    }

    #[test]
    fn missing_field_is_none() {
        assert!(extract_expires_at(r#"{"foo":"bar"}"#).is_none());
    }

    #[test]
    fn malformed_value_is_none() {
        // Right key, but the value is unparseable as RFC 3339.
        let s = r#"{"expiresAt":"not-a-date"}"#;
        assert!(extract_expires_at(s).is_none());
    }

    #[test]
    fn handles_whitespace_around_colon() {
        let s = r#"{ "expiresAt" : "2030-01-02T03:04:05+00:00" }"#;
        assert!(extract_expires_at(s).is_some());
    }
}
