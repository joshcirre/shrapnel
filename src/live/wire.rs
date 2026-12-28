//! What goes over the network is packed, and the script and the style only go once.
use super::{HTML, Host, SCRIPT, STYLE};
use axum::{
    body::{Body, HttpBody, to_bytes},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

/// Packing less than this saves nothing, because it fits in one packet anyway.
const LEAST: usize = 1400;
/// A page is packed again for everybody who asks, so this is about speed.
const QUICK: u8 = 3;

/// The script and the style by what is in them. A browser can keep those for as
/// long as it likes, and the page of a new version asks for others.
pub static SCRIPT_ID: LazyLock<String> = LazyLock::new(|| id(&SCRIPT));
pub static STYLE_ID: LazyLock<String> = LazyLock::new(|| id(&STYLE));
pub static PAGE: LazyLock<String> = LazyLock::new(|| {
    HTML.replace("\"/app.js\"", &format!("\"/app.js?{}\"", *SCRIPT_ID))
        .replace("\"/style.css\"", &format!("\"/style.css?{}\"", *STYLE_ID))
});
pub const KEEP: &str = "public, max-age=31536000, immutable";

fn id(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// A script or style that was asked for by what is in it. After an upgrade, an
/// older page can still ask for the one before, and mustn't keep this as that.
pub(super) fn keep(mut response: Response, query: Option<&str>, id: &str) -> Response {
    if query == Some(id) {
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(KEEP));
    }
    response
}

/// Whether the browser takes gzip, by name or with a `*`.
fn takes_gzip(headers: &HeaderMap) -> bool {
    let mut any = false;
    for offer in headers.get_all(header::ACCEPT_ENCODING) {
        for offer in offer.to_str().unwrap_or_default().split(',') {
            let mut words = offer.split(';').map(str::trim);
            let name = words.next().unwrap_or_default();
            let refused = words.any(|word| {
                let weight = word.strip_prefix("q=").or(word.strip_prefix("Q="));
                weight.is_some_and(|it| it.trim().parse() == Ok(0.0))
            });
            if name.eq_ignore_ascii_case("gzip") {
                return !refused;
            }
            any |= name == "*" && !refused;
        }
    }
    any
}

impl Host {
    /// A packaged app talks to itself, where packing only takes time.
    pub(super) fn packs(&self, headers: &HeaderMap) -> bool {
        !self.personal && takes_gzip(headers)
    }
}

pub(super) async fn pack(response: Response, takes: bool) -> Response {
    let size = response.body().size_hint().exact().unwrap_or_default() as usize;
    if response.status() == StatusCode::SWITCHING_PROTOCOLS || size < LEAST {
        return response;
    }
    let (mut head, body) = response.into_parts();
    let vary = HeaderValue::from_static("Accept-Encoding");
    head.headers.insert(header::VARY, vary);
    if !takes {
        return Response::from_parts(head, body);
    }
    // It is in memory already, so this only takes it out again.
    let Ok(bytes) = to_bytes(body, size).await else {
        return super::response(500, "text/plain", "Cannot send this.");
    };
    let plain = bytes.clone();
    // A large page takes a while, and others wait for this thread.
    let body = match tokio::task::spawn_blocking(move || gzip(&plain)).await {
        Ok(packed) => {
            let gzip = HeaderValue::from_static("gzip");
            head.headers.insert(header::CONTENT_ENCODING, gzip);
            Body::from(packed)
        }
        Err(_) => Body::from(bytes),
    };
    Response::from_parts(head, body)
}

fn gzip(plain: &[u8]) -> Vec<u8> {
    let mut packed = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    packed.extend(miniz_oxide::deflate::compress_to_vec(plain, QUICK));
    packed.extend(crc32(plain).to_le_bytes());
    packed.extend((plain.len() as u32).to_le_bytes());
    packed
}

fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let mut value = at as u32;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ (0xedb8_8320 * (value & 1));
                bit += 1;
            }
            table[at] = value;
            at += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |crc, byte| {
        (crc >> 8) ^ TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checksum_is_the_one_of_gzip() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn only_a_browser_that_takes_gzip_gets_it() {
        for (offer, takes) in [
            ("gzip, deflate, br, zstd", true),
            ("br, GZIP;q=0.5", true),
            ("*", true),
            ("*, gzip;q=0", false),
            ("gzip;q=0, *", false),
            ("gzip; q=0.0", false),
            ("identity, br", false),
            ("", false),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_ENCODING, offer.parse().unwrap());
            assert_eq!(takes_gzip(&headers), takes, "{offer}");
        }
        assert!(!takes_gzip(&HeaderMap::new()));
    }

    #[test]
    fn the_page_asks_for_its_own_script_and_style() {
        assert!(PAGE.contains(&format!("src=\"/app.js?{}\"", *SCRIPT_ID)));
        assert!(PAGE.contains(&format!("href=\"/style.css?{}\"", *STYLE_ID)));
    }
}
