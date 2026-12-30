//! Turns whatever people paste into download links. Shared by the server and `ariadeck-cli`.
//! aria2 percent-encodes spaces and non-ASCII characters itself, so links are kept as written.
use base64::Engine;

const SCHEMES: [&str; 6] = ["http://", "https://", "ftp://", "sftp://", "magnet:", "thunder://"];

fn starts_with_scheme(s: &str) -> bool {
    let s = s.trim_start_matches(['<', '"', '\'']);
    SCHEMES.iter().any(|p| s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p)))
}

/// Split pasted text into links. A new link starts at a new line, or at whitespace that is
/// followed by a scheme; any other whitespace belongs to the link (file names with spaces).
#[allow(dead_code)] // used by the CLI
pub fn split(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split(['\n', '\r']) {
        let mut start = 0;
        let mut previous_space = false;
        for (i, c) in line.char_indices() {
            // Only split after something that is itself a link: "my file http://x" stays whole.
            if previous_space && !c.is_whitespace() && starts_with_scheme(&line[i..]) && starts_with_scheme(line[start..i].trim()) {
                out.push(normalize(&line[start..i]));
                start = i;
            }
            previous_space = c.is_whitespace();
        }
        out.push(normalize(&line[start..]));
    }
    out.retain(|l| !l.is_empty());
    out
}

/// Clean one link: wrapping quotes or <>, a missing scheme, thunder:// wrapping.
pub fn normalize(link: &str) -> String {
    let mut s = link.trim();
    for (open, close) in [('<', '>'), ('"', '"'), ('\'', '\''), ('“', '”')] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close)) { s = inner.trim(); }
    }
    let s: String = s.chars().filter(|c| !c.is_control() && *c != '\u{200b}' && *c != '\u{feff}').collect();
    if let Some(data) = s.get(..10).filter(|h| h.eq_ignore_ascii_case("thunder://")).map(|_| s[10..].trim_end_matches('/')) {
        // thunder://base64("AA" + url + "ZZ")
        if let Some(url) = base64::engine::general_purpose::STANDARD.decode(data).ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|t| t.strip_prefix("AA").and_then(|t| t.strip_suffix("ZZ")).map(str::to_string)) {
            return url;
        }
    }
    // "host.tld/path" without a scheme.
    let host = s.split(['/', '?']).next().unwrap_or("");
    if !s.is_empty() && !starts_with_scheme(&s) && !s.contains("://") && s.contains('/')
        && host.contains('.') && !host.starts_with('.') && !host.contains(char::is_whitespace) {
        return format!("http://{s}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_stay_inside_a_link() {
        let url = "https://nw28.seedr.cc/ff_get/87348/6054131457/Make It Japanese -  Simple Recipes for Everyone  A Cookbook.pdf?st=nL7rkjwYEFqtBesXEsrprg&e=1798747483";
        assert_eq!(split(url), vec![url]);
        assert_eq!(split(&format!("  \"{url}\"  ")), vec![url]);
        assert_eq!(split(&format!("{url} magnet:?xt=urn:btih:abc\nhttp://a.test/x")).len(), 3);
    }

    #[test]
    fn odd_forms_are_repaired() {
        assert_eq!(normalize("<www.example.com/a b.iso>"), "http://www.example.com/a b.iso");
        assert_eq!(normalize("thunder://QUFodHRwOi8vYS50ZXN0L2YuemlwWlo="), "http://a.test/f.zip");
        assert_eq!(normalize("file:///etc/passwd"), "file:///etc/passwd");
        assert_eq!(normalize("not a link"), "not a link");
    }
}
