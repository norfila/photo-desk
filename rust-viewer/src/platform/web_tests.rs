//! What a download must do on every system, tried on a small server of its own.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// Answers one request by its path.
fn answer(mut stream: TcpStream) {
    let mut request = Vec::new();
    let mut piece = [0; 1024];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut piece) {
            Ok(length) if length > 0 => request.extend_from_slice(&piece[..length]),
            _ => return,
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let mut respond = |status: &str, headers: &str, body: &[u8]| {
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n", body.len());
        let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
    };
    match request.split(' ').nth(1).unwrap_or_default() {
        "/tile" => respond("200 OK", "", b"\x89PNG\0picture"),
        "/agent" => {
            let agent = request.lines().find_map(|line| line.to_lowercase().starts_with("user-agent: ").then(|| line[12..].to_owned()));
            respond("200 OK", "", agent.unwrap_or_default().as_bytes());
        }
        "/moved" => respond("302 Found", "Location: /tile\r\n", b""),
        "/large" => respond("200 OK", "", &[7; 2001]),
        "/never" => std::thread::sleep(Duration::from_secs(8)),
        _ => respond("404 Not Found", "", b"no such tile"),
    }
}

pub fn downloads_as_the_map_needs_them(download: impl Fn(&str, usize, Duration) -> Result<Vec<u8>, String>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    let get = |path: &str| download(&format!("{address}{path}"), 2000, Duration::from_secs(20));
    assert_eq!(get("/tile").as_deref(), Ok(&b"\x89PNG\0picture"[..]));
    assert_eq!(get("/tile").as_deref(), Ok(&b"\x89PNG\0picture"[..]), "again");
    assert_eq!(get("/agent").as_deref(), Ok(crate::tiles::USER_AGENT.as_bytes()), "the server learns who asks");
    assert_eq!(get("/moved").as_deref(), Ok(&b"\x89PNG\0picture"[..]), "where it was moved to");
    assert_eq!(get("/missing"), Err("HTTP 404".into()), "an error page is no picture");
    assert!(get("/large").is_err(), "more than a tile can be");
    let start = Instant::now();
    assert!(download(&format!("{address}/never"), 2000, Duration::from_secs(1)).is_err());
    assert!(start.elapsed() < Duration::from_secs(6), "nobody waits for a server that says nothing");
    assert!(get("/tile").is_ok(), "and it goes on after that");
    assert!(download("not an address", 2000, Duration::from_secs(2)).is_err());
}
