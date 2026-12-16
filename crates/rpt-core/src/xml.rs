//! A dependency-free XML nesting scan (PR11 robustness).
//!
//! The XML parser we use (`roxmltree`) recurses once per element
//! (`parse_content` ↔ `parse_element`), so a document nested deeply enough
//! overflows the native (and wasm) stack before any typed error can be
//! produced. Callers that hand untrusted bytes to the parser must bound the
//! nesting first; this module is the shared, allocation-free scan.
//!
//! The scan is deliberately conservative and does not validate XML:
//!
//! - comments, CDATA sections, processing instructions and declarations are
//!   skipped (their content never counts as nesting);
//! - a start tag counts one level unless it is self-closing;
//! - an end tag closes one level (saturating at zero);
//! - quoted attribute values may contain `>` and `<` without affecting the
//!   count.
//!
//! A malformed source may scan higher than its real nesting; the caller's
//! parser rejects it right after. The value is the maximum open depth with the
//! root element at 1.

/// Returns the maximum open element depth of `text` (root element = 1).
///
/// Text outside markup is ignored. The scan never allocates.
pub fn max_nesting(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    let mut depth = 0usize;
    let mut max = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        let rest = &bytes[index + 1..];
        if rest.starts_with(b"!--") {
            index = skip_past(bytes, index + 4, b"-->");
            continue;
        }
        if rest.starts_with(b"![CDATA[") {
            index = skip_past(bytes, index + 9, b"]]>");
            continue;
        }
        if rest.first() == Some(&b'!') {
            // A declaration: `<!DOCTYPE …>` (roxmltree refuses DTDs by default,
            // so a conservative skip to `>` is enough for the guard).
            index = skip_past(bytes, index + 2, b">");
            continue;
        }
        if rest.first() == Some(&b'?') {
            index = skip_past(bytes, index + 2, b"?>");
            continue;
        }
        if rest.first() == Some(&b'/') {
            depth = depth.saturating_sub(1);
            index = skip_past(bytes, index + 2, b">");
            continue;
        }
        // A start tag: find the closing `>` outside quoted attribute values.
        let mut cursor = index + 1;
        let mut quote: Option<u8> = None;
        let mut self_closing = false;
        while cursor < bytes.len() {
            let byte = bytes[cursor];
            match quote {
                Some(active) => {
                    if byte == active {
                        quote = None;
                    }
                }
                None => match byte {
                    b'"' | b'\'' => quote = Some(byte),
                    b'>' => break,
                    _ => {}
                },
            }
            cursor += 1;
        }
        if cursor > index + 1 && bytes[cursor.saturating_sub(1)] == b'/' {
            self_closing = true;
        }
        if !self_closing {
            depth += 1;
            max = max.max(depth);
        }
        index = if cursor < bytes.len() {
            cursor + 1
        } else {
            bytes.len()
        };
    }
    max
}

fn skip_past(bytes: &[u8], from: usize, needle: &[u8]) -> usize {
    let mut cursor = from.min(bytes.len());
    while cursor + needle.len() <= bytes.len() {
        if &bytes[cursor..cursor + needle.len()] == needle {
            return cursor + needle.len();
        }
        cursor += 1;
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::max_nesting;

    #[test]
    fn counts_the_open_element_chain() {
        assert_eq!(max_nesting(""), 0);
        assert_eq!(max_nesting("plain text"), 0);
        assert_eq!(max_nesting("<a/>"), 0);
        assert_eq!(max_nesting("<a></a>"), 1);
        assert_eq!(max_nesting("<a><b><c/></b></a>"), 2);
        assert_eq!(max_nesting("<a><b></b><c><d/></c></a>"), 2);
    }

    #[test]
    fn comments_cdata_pi_and_declarations_do_not_count() {
        let text = r#"<?xml version="1.0"?>
<!-- <a><b><c> -->
<root><![CDATA[<a><b><c>]]><x/></root>"#;
        assert_eq!(max_nesting(text), 1);
        assert_eq!(max_nesting("<!DOCTYPE root><root/>"), 0);
    }

    #[test]
    fn quoted_attribute_values_may_carry_markup_characters() {
        let text = r#"<a title="x > y < z" other='</a>'><b/></a>"#;
        assert_eq!(max_nesting(text), 1);
    }

    #[test]
    fn malformed_input_saturates_and_never_panics() {
        assert_eq!(max_nesting("</a></b>"), 0);
        assert_eq!(max_nesting("<a><b><c>"), 3);
        assert_eq!(max_nesting("<a"), 1);
        assert_eq!(max_nesting("<!-- unterminated"), 0);
        assert_eq!(max_nesting("<![CDATA[ unterminated"), 0);
        assert_eq!(max_nesting("<?pi unterminated"), 0);
    }

    #[test]
    fn deeply_nested_input_is_measured() {
        let text = format!("{}{}", "<n>".repeat(300), "</n>".repeat(300));
        assert_eq!(max_nesting(&text), 300);
    }
}
