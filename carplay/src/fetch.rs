//! Reads a file from a web server, from any place in it on. The connection is encrypted, but whose certificate the
//! server shows doesn't matter, since an update's signature alone decides whether it goes in (update.rs).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::version::TLS13;
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned};

const PORT: u16 = 443;
// How many addresses there may be until the file's own. GitHub has three (measured 2026-12-24)
const ADDRESSES: usize = 5;
// How much a server may say before the file. GitHub says 6 KB (measured 2026-12-24)
const LONGEST: u64 = 64 << 10;
// How long a server may say nothing (chosen)
const SILENCE: Duration = Duration::from_secs(20);

type Connection = BufReader<StreamOwned<ClientConnection, TcpStream>>;

pub struct WebFile {
    /// When the server says that it is, in seconds since 1970, once something is read
    pub time: Option<u32>,

    address: String,
    // With the place in the file that it has got to
    connection: Option<(usize, Connection)>,
}

#[derive(Debug)]
struct Anyone;

impl ServerCertVerifier for Anyone {
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        aws_lc_rs::default_provider().signature_verification_algorithms.supported_schemes()
    }

    fn verify_server_cert(
        &self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8],
        _: UnixTime) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self, _: &[u8], _: &CertificateDer,
        _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self, _: &[u8], _: &CertificateDer,
        _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
}

impl WebFile {
    pub fn new(address: &str) -> Self {
        Self { time: None, address: address.into(), connection: None }
    }

    pub fn read(&mut self, place: usize, size: usize) -> io::Result<Vec<u8>> {
        let mut connection = match self.connection.take() {
            Some((at, connection)) if at == place => connection,
            _ => self.connect(place)?,
        };

        let mut data = vec![0; size];
        connection.read_exact(&mut data)?;
        self.connection = Some((place + size, connection));

        Ok(data)
    }

    // To the file from its byte `place` on
    fn connect(&mut self, place: usize) -> io::Result<Connection> {
        let settings = Arc::new(ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
            .with_protocol_versions(&[&TLS13]).map_err(io::Error::other)?
            .dangerous().with_custom_certificate_verifier(Arc::new(Anyone))
            .with_no_client_auth());

        let mut address = self.address.clone();
        for _ in 0..ADDRESSES {
            let Some((server, path)) = address.strip_prefix("https://").and_then(|rest| rest.split_once('/')) else {
                return Err(io::Error::other("the file's address isn't one"));
            };
            let (name, port) = match server.split_once(':') {
                Some((name, port)) => (name, port.parse().map_err(io::Error::other)?),
                None => (server, PORT),
            };

            // One name can have several addresses
            let socket = (name, port).to_socket_addrs()?.find_map(|at| TcpStream::connect_timeout(&at, SILENCE).ok())
                .ok_or_else(|| io::Error::other("the server is out of reach"))?;
            socket.set_read_timeout(Some(SILENCE))?;
            let name = ServerName::try_from(name.to_string()).map_err(io::Error::other)?;
            let encrypted = ClientConnection::new(settings.clone(), name).map_err(io::Error::other)?;
            let mut connection = BufReader::new(StreamOwned::new(encrypted, socket));
            let question = format!(
                "GET /{path} HTTP/1.1\r\nConnection: close\r\nHost: {server}\r\nRange: bytes={place}-\r\n\r\n");
            connection.get_mut().write_all(question.as_bytes())?;

            let head = head(&mut connection)?;
            self.time = time(&head);
            match moved(&head)? {
                None => return Ok(connection),
                Some(there) => address = there,
            }
        }

        Err(io::Error::other("the file is nowhere"))
    }
}

/// What a server says before the file
pub fn head(connection: &mut impl BufRead) -> io::Result<String> {
    let mut head = String::new();
    let mut lines = connection.take(LONGEST);
    while !head.ends_with("\r\n\r\n") {
        if lines.read_line(&mut head)? == 0 {
            return Err(io::Error::other("the server's answer has no end"));
        }
    }

    Ok(head)
}

/// The file's address, where that's another one
pub fn moved(head: &str) -> io::Result<Option<String>> {
    let status = head.lines().next().unwrap_or_default();
    match (status.split(' ').nth(1), field(head, "location")) {
        (Some("206"), _) => Ok(None),
        (Some("301" | "302" | "303" | "307" | "308"), Some(address)) => Ok(Some(address.into())),
        _ => Err(io::Error::other(format!("the server says {status}"))),
    }
}

pub fn time(head: &str) -> Option<u32> {
    let time = httpdate::parse_http_date(field(head, "date")?).ok()?;

    time.duration_since(UNIX_EPOCH).ok()?.as_secs().try_into().ok()
}

fn field<'head>(head: &'head str, wanted: &str) -> Option<&'head str> {
    let (_, value) = head.lines().filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted))?;

    Some(value.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(answer: &str) -> Result<Option<String>, String> {
        head(&mut answer.as_bytes()).and_then(|head| moved(&head)).map_err(|error| error.to_string())
    }

    #[test]
    fn follows_and_refuses() {
        assert_eq!(said("HTTP/1.1 206 Partial Content\r\nLocation: https://a/b\r\n\r\n"), Ok(None));
        assert_eq!(said("HTTP/1.1 302 Found\r\nlocation: https://a:4/b?c\r\n\r\n"), Ok(Some("https://a:4/b?c".into())));

        // The whole file, for a server that doesn't know of places in it, then no address, and no file
        for status in ["200 OK", "302 Found", "404 Not Found"] {
            assert_eq!(said(&format!("HTTP/1.1 {status}\r\n\r\n")), Err(format!("the server says HTTP/1.1 {status}")));
        }
        for endless in ["HTTP/1.1 206 Partial Content\r\n".into(), "a".repeat(LONGEST as usize) + "\r\n\r\n"] {
            assert_eq!(said(&endless), Err("the server's answer has no end".into()));
        }
    }

    #[test]
    fn knows_when_it_is() {
        // The seconds are from Linux's `date`
        assert_eq!(time("HTTP/1.1 206 a\r\ndate: Thu, 24 Dec 2026 22:15:09 GMT\r\n\r\n"), Some(1798150509));
        assert_eq!(time("HTTP/1.1 206 a\r\nDate: today\r\n\r\n"), None);
        assert_eq!(time("HTTP/1.1 206 a\r\n\r\n"), None);
    }
}
