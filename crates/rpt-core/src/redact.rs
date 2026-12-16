//! Shared secret redaction (PR8).
//!
//! The importers are the producer of every serialized surface that can carry a
//! connection fragment: `dataSources[].query`/`description` and the loss
//! payload of an `Open` row. This module is the Rust-side guard: the same
//! rules as the TS helper (`extension/src/redaction.ts`) for the shapes that
//! reach the `.rpts` / `.rptz` manifest and the ledger.
//!
//! The TS helper stays the comprehensive one for diagnostics, logs and MCP
//! responses; this one covers the producer-side surfaces without a regex
//! dependency (the workspace has none and the wasm build is size-sensitive).
//! Every value that follows a credential key is replaced, so a connection
//! string never leaks its server/database name either.

/// The replacement marker shared with the TS helper.
pub const REDACTED: &str = "[REDACTED]";

const CONNECTION_KEYS: [&str; 8] = [
    "data source",
    "server",
    "initial catalog",
    "database",
    "integrated security",
    "encrypt",
    "trustservercertificate",
    "connection timeout",
];

// The whole `key=value` fragment is replaced: the `Password=` / `Pwd=` spelling
// itself is the WP11 contract the fidelity test pins.
const SECRET_KEYS: [&str; 8] = [
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "user id",
    "uid",
    "user password",
];

const JSON_KEYS: [&str; 7] = [
    "password",
    "pwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "access_key",
];

/// Removes credentials from free text. Idempotent.
pub fn redact_secrets(text: &str) -> String {
    let mut out = redact_connection_segments(text);
    out = redact_bearer(&out);
    out = redact_url_userinfo(&out);
    out = redact_pem(&out);
    out = redact_json_keys(&out);
    out
}

/// `Key=value` pairs separated by `;`: the value is replaced, preserving the
/// key (and the leading whitespace of the segment).
fn redact_connection_segments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, segment) in text.split(';').enumerate() {
        if index > 0 {
            out.push(';');
        }
        let trimmed = segment.trim_start();
        let leading = &segment[..segment.len() - trimmed.len()];
        match trimmed.find('=') {
            Some(position)
                if SECRET_KEYS
                    .iter()
                    .any(|key| trimmed[..position].trim().eq_ignore_ascii_case(key)) =>
            {
                out.push_str(leading);
                out.push_str(REDACTED);
            }
            Some(position)
                if CONNECTION_KEYS
                    .iter()
                    .any(|key| trimmed[..position].trim().eq_ignore_ascii_case(key)) =>
            {
                out.push_str(leading);
                out.push_str(trimmed[..position].trim_end());
                out.push('=');
                out.push_str(REDACTED);
            }
            _ => out.push_str(segment),
        }
    }
    out
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
}

/// `Bearer <token>` and `Authorization: Bearer <token>`: the token is replaced.
fn redact_bearer(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(offset) = lower[index..].find("bearer") {
        let start = index + offset;
        out.push_str(&text[index..start]);
        out.push_str(&text[start..start + 6]);
        let mut cursor = start + 6;
        while cursor < text.len() && text.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        out.push_str(&text[start + 6..cursor]);
        let token_start = cursor;
        while cursor < text.len() && is_token_byte(text.as_bytes()[cursor]) {
            cursor += 1;
        }
        if cursor > token_start {
            out.push_str(REDACTED);
        } else {
            out.push_str(&text[token_start..cursor]);
        }
        index = cursor;
    }
    out.push_str(&text[index..]);
    out
}

/// `scheme://user:password@host`: the password is replaced.
fn redact_url_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(offset) = text[index..].find("://") {
        let scheme_end = index + offset;
        let authority_start = scheme_end + 3;
        out.push_str(&text[index..authority_start]);
        let rest = &text[authority_start..];
        let end = rest
            .find(|ch: char| ch == '/' || ch.is_whitespace())
            .unwrap_or(rest.len());
        let authority = &rest[..end];
        if let Some(at) = authority.rfind('@') {
            let userinfo = &authority[..at];
            if let Some(colon) = userinfo.rfind(':') {
                out.push_str(&userinfo[..colon]);
                out.push(':');
                out.push_str(REDACTED);
                out.push('@');
                out.push_str(&authority[at + 1..]);
                index = authority_start + end;
                continue;
            }
        }
        out.push_str(authority);
        index = authority_start + end;
    }
    out.push_str(&text[index..]);
    out
}

/// PEM private keys: the body is replaced.
fn redact_pem(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(begin_offset) = text[index..].find("-----BEGIN ") {
        let begin = index + begin_offset;
        let Some(header_offset) = text[begin..].find("PRIVATE KEY-----") else {
            break;
        };
        let header_end = begin + header_offset + "PRIVATE KEY-----".len();
        out.push_str(&text[index..header_end]);
        let Some(end_offset) = text[header_end..].find("-----END ") else {
            index = header_end;
            continue;
        };
        let end = header_end + end_offset;
        out.push_str(REDACTED);
        out.push_str(&text[end..end + 4]);
        index = end + 4;
    }
    out.push_str(&text[index..]);
    out
}

/// JSON/ini keys: `"password": "…"`, `token: …`. The value is replaced.
fn redact_json_keys(text: &str) -> String {
    let mut out = text.to_string();
    for key in JSON_KEYS {
        out = redact_json_key(&out, key);
    }
    out
}

fn redact_json_key(text: &str, key: &str) -> String {
    let pattern = format!("\"{key}\"");
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(offset) = lower[index..].find(&pattern) {
        let start = index + offset;
        let key_end = start + pattern.len();
        let Some(colon_offset) = text[key_end..].find(':') else {
            break;
        };
        let colon = key_end + colon_offset;
        out.push_str(&text[index..colon + 1]);
        let mut cursor = colon + 1;
        while cursor < text.len() && text.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        out.push_str(&text[colon + 1..cursor]);
        if cursor < text.len() && text.as_bytes()[cursor] == b'"' {
            let value_start = cursor + 1;
            let mut value_end = value_start;
            let mut escaped = false;
            while value_end < text.len() {
                let byte = text.as_bytes()[value_end];
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    break;
                }
                value_end += 1;
            }
            out.push('"');
            out.push_str(REDACTED);
            out.push('"');
            index = (value_end + 1).min(text.len());
        } else {
            let mut value_end = cursor;
            while value_end < text.len()
                && !matches!(text.as_bytes()[value_end], b',' | b'}' | b'\n' | b'\r')
            {
                value_end += 1;
            }
            out.push_str(REDACTED);
            index = value_end;
        }
    }
    out.push_str(&text[index..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_segments_are_redacted() {
        for input in [
            "Password=hunter2;User ID=sa",
            "Pwd=s3cr3t",
            "Data Source=db.internal;Initial Catalog=production",
            "Server=db;Database=reports;Integrated Security=false",
        ] {
            let output = redact_secrets(input);
            assert!(!output.contains("hunter2"), "{output}");
            assert!(!output.contains("s3cr3t"), "{output}");
            assert!(!output.contains("db.internal"), "{output}");
            assert!(!output.contains("production"), "{output}");
            assert!(!output.contains("reports"), "{output}");
            assert!(output.contains(REDACTED), "{output}");
        }
    }

    #[test]
    fn bearer_url_and_json_are_redacted() {
        let bearer = redact_secrets("Authorization: Bearer eyJhbGci.payload.signature");
        assert!(!bearer.contains("payload"), "{bearer}");
        let url = redact_secrets("postgres://reporter:pa55w0rd@db.internal:5432/reports");
        assert!(!url.contains("pa55w0rd"), "{url}");
        let json = redact_secrets(r#"{"password":"hunter2","token":"abc123"}"#);
        assert!(!json.contains("hunter2"), "{json}");
        assert!(!json.contains("abc123"), "{json}");
    }

    #[test]
    fn pem_is_redacted() {
        let pem = redact_secrets(
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----",
        );
        assert!(!pem.contains("MIIEowIBAAKCAQEA"), "{pem}");
        assert!(pem.contains(REDACTED), "{pem}");
    }

    #[test]
    fn idempotent_and_plain_text_is_unchanged() {
        let once = redact_secrets("Password=hunter2;");
        assert_eq!(redact_secrets(&once), once);
        assert_eq!(
            redact_secrets("the report failed with import.no-body"),
            "the report failed with import.no-body"
        );
    }
}
