//! Exercise the real IMAP codec over a private socket pair. No listener,
//! provider connection, disk, user credentials or model.
use super::*;
use std::os::unix::net::UnixStream;

#[test]
fn retries_only_until_a_transport_is_available() {
    let endpoints =
        ["[2001:db8::1]:993", "192.0.2.4:993", "192.0.2.5:993"].map(|s| s.parse().unwrap());
    let mut seen = Vec::new();
    let socket = connect_mail(endpoints.into_iter(), |addr, timeout| {
        seen.push(*addr);
        assert!(timeout <= Duration::from_secs(10));
        if addr.is_ipv6() {
            Err(std::io::ErrorKind::TimedOut.into())
        } else {
            Ok(*addr)
        }
    });
    assert_eq!(socket, Some(endpoints[1]));
    assert_eq!(seen, &endpoints[..2]);
}

const HEADER: &str = "Subject: Calendar\r\nFrom: team@example.test\r\n\r\n";
fn request(
    operation: &str,
    input: &str,
    generation: u32,
    steps: Vec<(&'static str, String)>,
) -> Result<Value> {
    let (client, mut server) = UnixStream::pair().unwrap();
    for s in [&client, &server] {
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
    }
    let fixture = std::thread::spawn(move || {
        let mut lines = BufReader::new(server.try_clone().unwrap()).lines();
        write!(server, "* OK Ready\r\n").unwrap();
        let login = lines.next().unwrap().unwrap();
        let (tag, cmd) = login.split_once(' ').unwrap();
        assert!(cmd.starts_with("LOGIN "));
        write!(server, "{tag} OK Login\r\n").unwrap();
        for (command, response) in steps {
            let line = lines
                .next()
                .unwrap_or_else(|| panic!("Expected {command}"))
                .unwrap();
            let (tag, cmd) = line.split_once(' ').unwrap();
            assert!(cmd.starts_with(command), "{cmd}");
            if command == "EXAMINE " {
                write!(
                    server,
                    "* 1 EXISTS\r\n* OK [UIDVALIDITY {generation}] Current\r\n"
                )
                .unwrap();
            }
            write!(server, "{response}{tag} OK Done\r\n").unwrap();
        }
        assert!(lines.next().is_none());
    });
    let account = Account {
        email: "test@example.test".into(),
        provider: "Gmail".into(),
        host: "imap.gmail.com".into(),
        ..Default::default()
    };
    let result = imap_request(
        client,
        &account,
        "fixture",
        operation,
        input,
        0,
        "INBOX",
        None,
        &mut Cursor::default(),
    );
    fixture.join().unwrap();
    result
}
#[test]
fn discovers_searches_and_reads_without_marking_seen() {
    let logout = || ("LOGOUT", "* BYE Done\r\n".to_owned());
    let folders = request(
        "folders",
        "",
        7,
        vec![
            (
                "LIST ",
                "* LIST () \"/\" INBOX\r\n* LIST (\\Noselect) \"/\" Hidden\r\n".into(),
            ),
            logout(),
        ],
    )
    .unwrap();
    assert_eq!(folders, json!([{"id":"INBOX","name":"INBOX"}]));
    let page = request(
        "search_mail",
        "",
        7,
        vec![
            ("EXAMINE ", String::new()),
            ("UID SEARCH ALL", "* SEARCH 12\r\n".into()),
            (
                "UID FETCH 12 (UID INTERNALDATE BODY.PEEK[HEADER])",
                format!(
                    "* 1 FETCH (UID 12 BODY[HEADER] {{{}}}\r\n{HEADER})\r\n",
                    HEADER.len()
                ),
            ),
            logout(),
        ],
    )
    .unwrap();
    let first = &page["messages"][0];
    assert_eq!(first["subject"], "Calendar");
    let id = first["id"].as_str().unwrap();
    let message = format!("{HEADER}Friday");
    let body = request(
        "read_mail",
        id,
        7,
        vec![
            ("EXAMINE ", String::new()),
            (
                "UID FETCH 12 (UID RFC822.SIZE)",
                format!("* 1 FETCH (UID 12 RFC822.SIZE {})\r\n", message.len()),
            ),
            (
                "UID FETCH 12 (UID BODY.PEEK[]<0.",
                format!(
                    "* 1 FETCH (UID 12 BODY[]<0> {{{}}}\r\n{message})\r\n",
                    message.len()
                ),
            ),
            logout(),
        ],
    )
    .unwrap();
    assert_eq!(body["body"], "Friday");
    // A changed mailbox generation must abort before fetching the message.
    assert!(request("read_mail", id, 8, vec![("EXAMINE ", String::new())]).is_err());
}
