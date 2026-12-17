/// Turns what the user typed into a base URL (`ACCT-7`): `host`, `host:port` or a full
/// `http://` or `https://` URL with an optional path. No scheme and no port means
/// `http://host:8096`; a port without a scheme means `http://host:port`.
pub fn parse(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() || input.contains(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = match input.split_once("://") {
        Some((s, r)) if s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https") => {
            (Some(s.to_ascii_lowercase()), r)
        }
        Some(_) => return None,
        None => (None, input),
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let has_port = match authority.rsplit_once(':') {
        Some((host, port)) if !authority.ends_with(']') => {
            if host.is_empty() || port.parse::<u16>().is_err() {
                return None;
            }
            true
        }
        _ => false,
    };
    let (scheme, authority) = match (scheme, has_port) {
        (Some(s), _) => (s, authority.to_owned()),
        (None, true) => ("http".to_owned(), authority.to_owned()),
        (None, false) => ("http".to_owned(), format!("{authority}:8096")),
    };
    Some(format!("{scheme}://{authority}{path}"))
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn forms() {
        assert_eq!(parse("192.168.1.5").unwrap(), "http://192.168.1.5:8096");
        assert_eq!(parse("jelly.lan").unwrap(), "http://jelly.lan:8096");
        assert_eq!(parse("jelly.lan:8920").unwrap(), "http://jelly.lan:8920");
        assert_eq!(parse("http://jelly.lan").unwrap(), "http://jelly.lan");
        assert_eq!(parse("HTTPS://Jelly.lan/").unwrap(), "https://Jelly.lan");
        assert_eq!(
            parse("https://example.com/jellyfin/").unwrap(),
            "https://example.com/jellyfin"
        );
        assert_eq!(parse("  jelly.lan  ").unwrap(), "http://jelly.lan:8096");
    }

    #[test]
    fn rejects() {
        for bad in [
            "",
            "  ",
            "ftp://x",
            "http://",
            "a b",
            "host:notaport",
            ":8096",
            "u@h",
        ] {
            assert!(parse(bad).is_none(), "{bad:?}");
        }
    }
}
