//! Lightweight pure-Rust DuckDuckGo HTML search helper (zero external crates).

use crate::net::{http_get_url, url_encode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

pub fn search_web(query: &str, limit: usize) -> Result<Vec<WebHit>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let url = format!("https://html.duckduckgo.com/html/?q={}", url_encode(q));
    let headers = [(
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36",
    )];
    let (status, body) = http_get_url(&url, &headers, 256 * 1024)?;
    if status >= 400 {
        return Err(format!("DuckDuckGo HTTP {status}"));
    }
    let html = String::from_utf8_lossy(&body);
    Ok(parse_ddg_html(&html, limit))
}

pub fn format_web_context(hits: &[WebHit]) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let mut out = String::from("Web search results (cite relevant sources concisely):\n");
    for (i, h) in hits.iter().enumerate() {
        out.push_str(&format!("{}. {} ({})\n   {}\n", i + 1, h.title, h.url, h.snippet));
    }
    out
}

fn decode_basic_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&#x27;", "'")
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    decode_basic_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn percent_decode_lossy(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(decode_basic_entities(&tag[start..end]))
}

fn clean_ddg_href(raw_href: &str) -> String {
    let normalized = if raw_href.starts_with("//") {
        format!("https:{raw_href}")
    } else {
        raw_href.to_string()
    };
    if let Some(pos) = normalized.find("uddg=") {
        let rest = &normalized[pos + 5..];
        let end = rest.find('&').unwrap_or(rest.len());
        return percent_decode_lossy(&rest[..end]);
    }
    normalized
}

pub fn parse_ddg_html(html: &str, limit: usize) -> Vec<WebHit> {
    let mut results = Vec::new();
    let mut cursor = 0usize;
    while results.len() < limit {
        let Some(pos) = html[cursor..].find("result__a") else {
            break;
        };
        let marker = cursor + pos;
        let a_start = html[..marker].rfind("<a").unwrap_or(marker);
        let Some(tag_end_rel) = html[a_start..].find('>') else {
            break;
        };
        let tag_end = a_start + tag_end_rel;
        let tag = &html[a_start..=tag_end];
        let Some(close_rel) = html[tag_end..].find("</a>") else {
            break;
        };
        let title = strip_html_tags(&html[tag_end + 1..tag_end + close_rel]);
        let url = extract_attr(tag, "href")
            .map(|h| clean_ddg_href(&h))
            .unwrap_or_default();

        let search_after = tag_end + close_rel + 4;
        let window_end = (search_after + 1400).min(html.len());
        let snippet = if let Some(sp) = html[search_after..window_end].find("result__snippet") {
            let s_marker = search_after + sp;
            if let Some(s_open_rel) = html[s_marker..].find('>') {
                let s_open = s_marker + s_open_rel + 1;
                let s_close = html[s_open..]
                    .find("</a>")
                    .or_else(|| html[s_open..].find("</div>"))
                    .unwrap_or(0);
                strip_html_tags(&html[s_open..s_open + s_close])
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        if !title.is_empty() && !url.is_empty() {
            results.push(WebHit {
                title,
                url,
                snippet,
            });
        }
        cursor = search_after;
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mock_ddg_results() {
        let html = r#"
          <div class="result">
            <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F&rut=abc">Rust &amp; Friends</a>
            <a class="result__snippet">A <b>fast</b> systems language.</a>
          </div>
        "#;
        let hits = parse_ddg_html(html, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Rust & Friends");
        assert_eq!(hits[0].url, "https://rust-lang.org/");
        assert_eq!(hits[0].snippet, "A fast systems language.");
    }
}
