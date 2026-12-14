// SPDX-License-Identifier: GPL-3.0-only
//! QR codes and barcodes (Decoder.kt, ScanContent.kt): decoded on the phone with rxing (the Rust
//! port of ZXing), and what a code holds as far as CameraCtrl acts on it: a link, a Wi-Fi
//! network, or text.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    Wep,
    Wpa,
    Sae,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// An http(s) address; opened only when Open is tapped, with the full address shown.
    Link { raw: String, url: String },
    Wifi { raw: String, ssid: String, password: Option<String>, security: Security, hidden: bool },
    Text { raw: String },
}

impl Content {
    pub fn raw(&self) -> &str {
        match self {
            Content::Link { raw, .. } | Content::Wifi { raw, .. } | Content::Text { raw } => raw,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    pub content: Content,
    /// The code type as ZXing names it (QR_CODE, EAN_13, ...).
    pub format: String,
}

/// Codes longer than this are shown as text only.
pub const MAX_LENGTH: usize = 8192;

pub fn parse(text: &str) -> Content {
    if text.chars().count() > MAX_LENGTH {
        return Content::Text { raw: text.to_string() };
    }
    let t = text.trim();
    if t.len() >= 5 && t[..5].eq_ignore_ascii_case("WIFI:") {
        if let Some(w) = parse_wifi(text, t) {
            return w;
        }
    }
    if let Some(u) = link(t) {
        return Content::Link { raw: text.to_string(), url: u };
    }
    Content::Text { raw: text.to_string() }
}

/// The address, when [t] is a single http(s) URL with a host.
pub fn link(t: &str) -> Option<String> {
    if t.is_empty() || t.chars().any(|c| c.is_whitespace() || (c as u32) < 0x20) {
        return None;
    }
    let (scheme, rest) = t.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let rest = rest.strip_prefix("//")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = if host_port.starts_with('[') { host_port.split(']').next().map(|h| h.trim_start_matches('[')).unwrap_or("") } else { host_port.split(':').next().unwrap_or("") };
    if host.is_empty() {
        return None;
    }
    Some(t.to_string())
}

fn unquote(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') { s[1..s.len() - 1].to_string() } else { s.to_string() }
}

/// WIFI:T:WPA;S:name;P:password;H:true;; with `\` escaping.
pub fn parse_wifi(raw: &str, t: &str) -> Option<Content> {
    let body: Vec<char> = t[5..].chars().collect();
    let mut fields: std::collections::HashMap<String, String> = Default::default();
    let mut cur = String::new();
    let mut key: Option<String> = None;
    let mut i = 0;
    while i < body.len() {
        let ch = body[i];
        if ch == '\\' && i + 1 < body.len() {
            cur.push(body[i + 1]);
            i += 1;
        } else if ch == ':' && key.is_none() {
            key = Some(cur.to_uppercase());
            cur.clear();
        } else if ch == ';' {
            if let Some(k) = key.take() {
                fields.entry(k).or_insert_with(|| cur.clone());
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    if let Some(k) = key {
        fields.entry(k).or_insert(cur);
    }
    let ssid = fields.get("S").map(|s| unquote(s)).filter(|s| !s.is_empty())?;
    let kind = fields.get("T").cloned().unwrap_or_default().to_uppercase();
    let password = fields.get("P").map(|s| unquote(s)).filter(|s| !s.is_empty());
    let security = if kind == "NOPASS" || (kind.is_empty() && password.is_none()) {
        Security::Open
    } else if kind == "WEP" {
        Security::Wep
    } else if kind == "WPA" || kind == "WPA2" || (kind.is_empty() && password.is_some()) {
        Security::Wpa
    } else if kind == "SAE" || kind == "WPA3" {
        Security::Sae
    } else {
        Security::Unknown
    };
    let hidden = fields.get("H").map(|h| h.eq_ignore_ascii_case("true")).unwrap_or(false);
    Some(Content::Wifi { raw: raw.to_string(), ssid, password: if security == Security::Open { None } else { password }, security, hidden })
}

fn format_name(f: &rxing::BarcodeFormat) -> String {
    use rxing::BarcodeFormat::*;
    match f {
        AZTEC => "AZTEC",
        CODABAR => "CODABAR",
        CODE_39 => "CODE_39",
        CODE_93 => "CODE_93",
        CODE_128 => "CODE_128",
        DATA_MATRIX => "DATA_MATRIX",
        EAN_8 => "EAN_8",
        EAN_13 => "EAN_13",
        ITF => "ITF",
        MAXICODE => "MAXICODE",
        PDF_417 => "PDF_417",
        QR_CODE => "QR_CODE",
        MICRO_QR_CODE => "MICRO_QR_CODE",
        RSS_14 => "RSS_14",
        RSS_EXPANDED => "RSS_EXPANDED",
        UPC_A => "UPC_A",
        UPC_E => "UPC_E",
        _ => "CODE",
    }
    .to_string()
}

/// Looks for a code in a brightness picture; None when there is none.
pub fn decode(luma: Vec<u8>, w: u32, h: u32) -> Option<Scanned> {
    let mut hints = rxing::DecodeHints { TryHarder: Some(true), ..Default::default() };
    let r = rxing::helpers::detect_in_luma_with_hints(luma, w, h, None, &mut hints).ok()?;
    let text = r.getText().to_string();
    if text.is_empty() {
        return None;
    }
    Some(Scanned { content: parse(&text), format: format_name(r.getBarcodeFormat()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        assert!(matches!(parse("https://example.org/a?b"), Content::Link { .. }));
        assert!(matches!(parse("ftp://example.org"), Content::Text { .. }));
        assert!(matches!(parse("https://"), Content::Text { .. }));
        assert!(matches!(parse("http://a b"), Content::Text { .. }));
    }
    #[test]
    fn wifi() {
        let c = parse("WIFI:T:WPA;S:My\\;Net;P:\"pass\";H:true;;");
        assert_eq!(c, Content::Wifi { raw: "WIFI:T:WPA;S:My\\;Net;P:\"pass\";H:true;;".into(), ssid: "My;Net".into(), password: Some("pass".into()), security: Security::Wpa, hidden: true });
        let o = parse("WIFI:S:Cafe;;");
        assert!(matches!(o, Content::Wifi { security: Security::Open, password: None, .. }));
        assert!(matches!(parse("WIFI:T:WPA;;"), Content::Text { .. }));
    }
}
