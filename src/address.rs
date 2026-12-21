//! Where a `link` goes when a row fills in a part of it. A value stays a value
//! here. It can't turn one address into another, or pick what opens it.

const KINDS: [&str; 3] = ["https://", "mailto:", "tel:"];
/// Room for a letter in a `mailto:`. Programs to write mail cut off more.
const LIMIT: usize = 8000;
/// None of these can be in an address as they are.
const CLOSED: &str = "\"<>\\^`{|}";

/// What an address starts with, when it is one that a link can have.
pub fn kind(address: &str) -> Option<&'static str> {
    KINDS.into_iter().find(|kind| {
        let start = address.get(..kind.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(kind))
    })
}

/// A part that the program wrote down, or a value from one of its rows.
pub enum Part {
    Fixed(String),
    Value(String),
}

/// The whole address, or nothing when it goes nowhere, as for a client without
/// an email address.
pub fn address(parts: &[Part]) -> Option<String> {
    let mut found = match parts.first()? {
        Part::Fixed(text) => text.clone(),
        // It brings its own address, as `https://example.com/?page=2` does.
        Part::Value(text) => site(text.trim()),
    };
    let kind = kind(&found)?;
    found.replace_range(..kind.len(), kind);
    if kind != "tel:" {
        found = fixed(&found, kind);
    }
    for (at, part) in parts.iter().enumerate().skip(1) {
        match part {
            Part::Value(text) if text.trim().is_empty() && !found.contains('?') => return None,
            // With `.org`, `https://example.com{value}` is the address of others.
            Part::Value(_) if kind == "https://" && renamed(&found[8..], parts.get(at + 1)) => {
                return None;
            }
            Part::Fixed(text) | Part::Value(text) if kind == "tel:" => found.push_str(text),
            Part::Fixed(text) => found.push_str(&fixed(text, kind)),
            Part::Value(text) => {
                let name = kind == "mailto:" && !found.contains('?');
                let plain = |c: char| c.is_ascii_alphanumeric() || "-._~".contains(c);
                let mut text = text.trim().to_owned();
                // Only the letter itself has lines. A subject is one.
                if kind == "mailto:" && !name && !letter(&found) {
                    let lines = text.split(['\r', '\n']).filter(|line| !line.is_empty());
                    text = lines.collect::<Vec<_>>().join(" ");
                }
                found.push_str(&encoded(&text, |c| plain(c) || name && c == '@'));
            }
        }
    }
    if kind == "tel:" {
        found = kind.to_owned() + &number(&found[kind.len()..])?;
    }
    // A browser takes `..` for the way back, to another page than the program's.
    let dots =
        |part: &Part| matches!(part, Part::Value(text) if text.trim().bytes().all(|b| b == b'.'));
    let path = found.split(['?', '#']).next().unwrap_or_default();
    let back = parts[1..].iter().any(dots) && path.split('/').any(|s| s == "." || s == "..");
    (opens(&found) && !(kind == "https://" && back)).then_some(found)
}

/// Whether a value comes right after the whole name of a site, as it does in
/// `example.com{value}/a`, and not in `example.com:{value}` or `a.b{value}.com`.
fn renamed(found: &str, next: Option<&Part>) -> bool {
    let last = match next {
        Some(Part::Fixed(text)) => text.starts_with(['/', '?', '#', ':']),
        _ => true,
    };
    let host = !found.contains(['/', '?', '#', ':']) && !found.ends_with(['.', '-']);
    last && host && found.contains('.')
}

/// Whether what comes next is for the body of a mail.
fn letter(found: &str) -> bool {
    let last = found.rsplit(['?', '&']).next().unwrap_or_default();
    let name = last.split('=').next().unwrap_or_default();
    name.eq_ignore_ascii_case("body")
}

/// Whether the person's own browser, mail or phone may get this. The window of
/// an app asks it again before it hands anything over.
pub fn opens(address: &str) -> bool {
    let shown = |c: char| c.is_ascii_graphic() && !CLOSED.contains(c);
    let Some(kind) = kind(address).filter(|_| address.len() <= LIMIT) else {
        return false;
    };
    let rest = &address[kind.len()..];
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    address.chars().all(shown)
        && match kind {
            "tel:" => number(rest).as_deref() == Some(rest),
            "mailto:" if to.is_empty() => !query.is_empty(),
            // A line break among the names would start a header of its own.
            "mailto:" => to.contains('@') && !to.contains("%0") && !to.contains("%1"),
            _ => hosted(rest),
        }
}

/// `example.com/a` or `example.com:8080`. A name before an `@` would look like
/// the place it goes to, so there is none.
fn hosted(rest: &str) -> bool {
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.split_once(':').unwrap_or((host, "443"));
    // An é in a name is encoded. Nothing else is.
    let encoded = |code: &str| matches!(code.as_bytes(), [b'8'..=b'9' | b'A'..=b'F', _, ..]);
    let known = |part: &str| {
        let mut pieces = part.split('%');
        let letters = |piece: &str| {
            let letter = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
            piece.bytes().all(letter)
        };
        !part.is_empty()
            && pieces.next().is_some_and(letters)
            && pieces.all(|piece| encoded(piece) && letters(piece))
    };
    name.split('.').all(known) && port.parse::<u16>().is_ok()
}

/// What a phone dials. The 0 of `+31 (0)6` is only for people in the country.
fn number(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.starts_with('+') {
        true => text.replace("(0)", ""),
        false => text.to_owned(),
    };
    let number = text.replace([' ', '\u{a0}', '-', '.', '(', ')', '/'], "");
    let digits = number.strip_prefix('+').unwrap_or(&number);
    // Two numbers together are too long to be one.
    ((2..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()))
        .then_some(number)
}

/// Most people write `example.com` for the address of a site.
fn site(text: &str) -> String {
    let host = text.split('/').next().unwrap_or_default();
    let last = host.rsplit_once('.').map_or("", |(_, last)| last);
    let named = last.len() > 1 && last.bytes().all(|b| b.is_ascii_alphabetic());
    if named && !host.contains([':', '@']) {
        return format!("https://{text}");
    }
    text.to_owned()
}

/// Keeps what means something in an address, such as `&` and `%20`.
fn fixed(text: &str, kind: &str) -> String {
    // In a mail, `Order #5` is a subject and not the start of a section.
    let keep =
        |c: char| c.is_ascii_graphic() && !CLOSED.contains(c) && (c != '#' || kind != "mailto:");
    let mut pieces = text.split('%');
    let mut out = encoded(pieces.next().unwrap_or_default(), keep);
    for piece in pieces {
        let code = piece.as_bytes().get(..2);
        let code = code.is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit));
        out.push_str(if code { "%" } else { "%25" });
        out.push_str(&encoded(piece, keep));
    }
    out
}

fn encoded(text: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::new();
    // Only the two of them together are a new line in a mail.
    for c in text.replace("\r\n", "\n").replace('\n', "\r\n").chars() {
        if keep(c) {
            out.push(c);
            continue;
        }
        let mut bytes = [0; 4];
        for byte in c.encode_utf8(&mut bytes).bytes() {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values are between braces.
    fn to(text: &str) -> Option<String> {
        let mut parts = vec![];
        for (at, piece) in text.split(['{', '}']).enumerate() {
            match at % 2 {
                0 if piece.is_empty() => {}
                0 => parts.push(Part::Fixed(piece.into())),
                _ => parts.push(Part::Value(piece.into())),
            }
        }
        address(&parts)
    }

    #[test]
    fn a_value_stays_a_value() {
        for (text, found) in [
            ("mailto:{anna@example.com}", "mailto:anna@example.com"),
            ("mailto:{ a+b@example.com }", "mailto:a%2Bb@example.com"),
            (
                "mailto:{a@b.nl}?subject=Invoice {2026/4 & more}",
                "mailto:a@b.nl?subject=Invoice%202026%2F4%20%26%20more",
            ),
            (
                "mailto:{a@b.nl}?subject=Order #{5}&body=Dear {José},\n\n10% off\n",
                "mailto:a@b.nl?subject=Order%20%235&body=Dear%20Jos%C3%A9,%0D%0A%0D%0A10%25%20off%0D%0A",
            ),
            ("mailto:{a@b.nl}?subject={}", "mailto:a@b.nl?subject="),
            ("mailto:?subject={Hi}", "mailto:?subject=Hi"),
            // Nobody else gets a copy.
            ("mailto:{a@b.nl?bcc=c@d.nl}", "mailto:a@b.nl%3Fbcc%3Dc@d.nl"),
            ("tel:{+31 (0)6-12 34 56 78}", "tel:+31612345678"),
            ("tel:{(010) 123.45.67}", "tel:0101234567"),
            ("tel:+31{612345678}", "tel:+31612345678"),
            ("tel:112", "tel:112"),
            (
                "https://example.com/orders/{a/b?c}/",
                "https://example.com/orders/a%2Fb%3Fc/",
            ),
            (
                "https://example.com/find?q={Café & co}&page=2#top",
                "https://example.com/find?q=Caf%C3%A9%20%26%20co&page=2#top",
            ),
            ("https://example.com/?q={}", "https://example.com/?q="),
            ("https://{shop}.example.com", "https://shop.example.com"),
            ("https://{www.example.com}", "https://www.example.com"),
            (
                "https://eu.shop{7}.example.com/",
                "https://eu.shop7.example.com/",
            ),
            ("https://example.{org}/a", "https://example.org/a"),
            ("https://example.com:{8080}/a", "https://example.com:8080/a"),
            (
                "https://example.com/a/../{b}?c=..",
                "https://example.com/a/../b?c=..",
            ),
            ("https://example.com/v{1.}{.2}", "https://example.com/v1..2"),
            // Only the letter has lines.
            (
                "mailto:a@b.nl?subject={Two\r\nlines\n}&body={Two\nlines}",
                "mailto:a@b.nl?subject=Two%20lines&body=Two%0D%0Alines",
            ),
            // A value that is the whole address.
            (
                "{https://example.com/a?b=c%20d e}",
                "https://example.com/a?b=c%20d%20e",
            ),
            ("{ HTTPS://Example.com:8080/ }", "https://Example.com:8080/"),
            ("{www.example.com/shop}", "https://www.example.com/shop"),
            (
                "{https://café.example}/menu",
                "https://caf%C3%A9.example/menu",
            ),
            ("{mailto:a@b.nl}", "mailto:a@b.nl"),
        ] {
            assert_eq!(to(text).as_deref(), Some(found), "{text}");
            assert!(opens(found));
        }
    }

    #[test]
    fn what_goes_nowhere_is_no_address() {
        for text in [
            "{}",
            "{none}",
            "{a@b.nl}",
            "{Dr. Smith}",
            "mailto:{}",
            "mailto:{}?subject=Hi",
            "mailto:{Anna}",
            "mailto:",
            // Another header in the place of a name.
            "mailto:{a@b.nl\nBcc: c@d.nl}",
            "tel:{}",
            "tel:{ask Anna}",
            "tel:{06-12345678 or 06-87654321}",
            "tel:{06 1234 5678 / 06 8765 4321}",
            "tel:{*21*0612345678#}",
            "https://{}",
            "https://example.com/{}/edit",
            "https://",
            "https:///a",
            "https://a..b",
            "https://example.com:port/",
            // The place would be example.org.
            "https://example.com{@example.org}",
            "https://example.com{.example.org}",
            "https://example.com{8080}/a",
            "https://example.com{.}{org}",
            // It would be another page.
            "https://example.com/orders/{..}/delete",
            "https://example.com/orders/{.}{.}",
            "{https://example.com@example.org/}",
            "https://{example.org/}.example.com",
            "{http://example.com}",
            "{file:///etc/hosts}",
            "{javascript:alert(1)}",
            "{ java\nscript:alert(1)}",
            "{//example.com}",
            "{data:text/html,hi}",
        ] {
            assert_eq!(to(text), None, "{text}");
        }
        let long = "a".repeat(LIMIT);
        assert_eq!(to(&format!("mailto:a@b.nl?body={{{long}}}")), None);
        for text in [
            "",
            "open",
            "http://127.0.0.1:8080/",
            "https://example.com/a b",
            "https://example.com/\"",
            "https://example.com/é",
            "https://example.com/\u{7}",
            "tel:12 34",
            "x-apple.systempreferences:",
            "-a Calculator",
        ] {
            assert!(!opens(text), "{text}");
        }
    }
}
