use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const PORT: u16 = 7359;
const QUESTION: &[u8] = b"Who is JellyfinServer?";

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub address: String,
}

/// One reply of the Jellyfin discovery protocol (`ACCT-6`): JSON with `Id`, `Name`
/// and `Address`. Anything else gives `None`.
pub fn parse_reply(data: &[u8]) -> Option<Found> {
    let v: Value = serde_json::from_slice(data).ok()?;
    let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Some(Found {
        id: text("Id")?,
        address: text("Address")?,
        name: text("Name").unwrap_or_default(),
    })
}

/// Sends the question to `target` (the broadcast address in the app) and collects the
/// replies for `window`, one per `Id`. Network errors give what was found so far.
pub async fn probe(target: &str, window: Duration) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let Ok(socket) = gio::Socket::new(
        gio::SocketFamily::Ipv4,
        gio::SocketType::Datagram,
        gio::SocketProtocol::Udp,
    ) else {
        return found;
    };
    socket.set_broadcast(true);
    socket.set_blocking(false);
    let Some(addr) = target.parse::<std::net::SocketAddrV4>().ok().map(|a| {
        gio::InetSocketAddress::new(
            &gio::InetAddress::from_string(&a.ip().to_string()).unwrap(),
            a.port(),
        )
    }) else {
        return found;
    };
    if socket
        .send_to(Some(&addr), QUESTION, gio::Cancellable::NONE)
        .is_err()
    {
        return found;
    }
    let until = Instant::now() + window;
    let mut buf = [0u8; 2048];
    while Instant::now() < until {
        match socket.receive_from(&mut buf, gio::Cancellable::NONE) {
            Ok((n, _)) => {
                if let Some(reply) = parse_reply(&buf[..n])
                    && !found.iter().any(|f| f.id == reply.id)
                {
                    found.push(reply);
                }
            }
            Err(e) if e.matches(gio::IOErrorEnum::WouldBlock) => {
                glib::timeout_future(Duration::from_millis(50)).await;
            }
            Err(_) => break,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    #[test]
    fn replies() {
        crate::test_support::warm_up();
        let ok = br#"{"Address":"http://10.0.0.5:8096","Id":"abc","Name":"Home","EndpointAddress":null}"#;
        assert_eq!(
            parse_reply(ok).unwrap(),
            Found {
                id: "abc".into(),
                name: "Home".into(),
                address: "http://10.0.0.5:8096".into()
            }
        );
        for bad in [
            &b"nope"[..],
            b"{}",
            br#"{"Id":"x"}"#,
            br#"{"Address":"a","Id":""}"#,
        ] {
            assert!(parse_reply(bad).is_none());
        }
    }

    #[test]
    fn probing_lists_each_server_once() {
        crate::test_support::warm_up();
        let responder = UdpSocket::bind("127.0.0.1:0").unwrap();
        let target = responder.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            let (n, from) = responder.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], b"Who is JellyfinServer?");
            let one = br#"{"Address":"http://10.0.0.5:8096","Id":"abc","Name":"Home"}"#;
            let two = br#"{"Address":"http://10.0.0.6:8096","Id":"def","Name":"Den"}"#;
            for reply in [&one[..], b"garbage", one, two] {
                responder.send_to(reply, from).unwrap();
            }
        });
        let ctx = glib::MainContext::new();
        let found = ctx
            .with_thread_default(|| ctx.block_on(probe(&target, Duration::from_millis(400))))
            .unwrap();
        let ids: Vec<_> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["abc", "def"], "a repeat and garbage are ignored");
    }

    #[test]
    fn silence_and_bad_targets_list_nothing() {
        crate::test_support::warm_up();
        let quiet = UdpSocket::bind("127.0.0.1:0").unwrap();
        let target = quiet.local_addr().unwrap().to_string();
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            assert!(
                ctx.block_on(probe(&target, Duration::from_millis(150)))
                    .is_empty()
            );
            assert!(
                ctx.block_on(probe("not an address", Duration::from_millis(50)))
                    .is_empty()
            );
        })
        .unwrap();
    }
}
