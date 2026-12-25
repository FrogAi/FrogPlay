//! The form of what's asked and answered on a CarPlay connection: lines of text, then a body (RTSP, RFC 2326).

use std::io;

/// What a property list is called
pub const PLIST: &str = "application/x-apple-binary-plist";

const END: &[u8] = b"\r\n\r\n";
// The longest that's taken (chosen). An accessory message of 64 KB comes with a wrapper around it
const BODY: usize = 128 << 10;
const HEAD: usize = 16 << 10;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub body: Vec<u8>,
    pub method: String,
    pub number: String,
    pub path: String,
}

/// `kind` says what's in the body, where there is one
pub fn answer(status: &str, number: &str, kind: &str, body: &[u8]) -> Vec<u8> {
    write(&format!("RTSP/1.0 {status}"), &[("CSeq", number), ("Content-Type", kind)], body)
}

/// One of ours, with a property list
pub fn ask(method: &str, path: &str, number: u32, body: &[u8]) -> Vec<u8> {
    write(&format!("{method} {path} RTSP/1.0"), &[("CSeq", &number.to_string()), ("Content-Type", PLIST)], body)
}

/// Takes the first request out of `data`, once it's whole
pub fn take(data: &mut Vec<u8>) -> io::Result<Option<Request>> {
    let end = data.windows(END.len()).position(|bytes| bytes == END);
    if end.unwrap_or(data.len()) > HEAD {
        return Err(io::Error::other("a request's lines are too long"));
    }
    let Some(end) = end else {
        return Ok(None);
    };

    let head = String::from_utf8_lossy(&data[..end]);
    let mut lines = head.split("\r\n");
    let mut words = lines.next().unwrap_or_default().split(' ').map(str::to_owned);
    let (Some(method), Some(path)) = (words.next(), words.next()) else {
        return Err(io::Error::other("a request names nothing"));
    };

    let mut number = String::new();
    let mut size = 0;
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        match name.to_ascii_lowercase().as_str() {
            "content-length" => size = value.trim().parse().unwrap_or(usize::MAX),
            "cseq" => number = value.trim().to_owned(),
            _ => {}
        }
    }
    if size > BODY {
        return Err(io::Error::other("a request is too long"));
    }

    let start = end + END.len();
    if data.len() < start + size {
        return Ok(None);
    }
    let body = data[start..start + size].to_vec();
    data.drain(..start + size);

    Ok(Some(Request { body, method, number, path }))
}

/// Begins with its `first` line and what's `said` about it. Without a body it says nothing about that
pub fn write(first: &str, said: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut head = format!("{first}\r\n");
    for (name, value) in said {
        if *name != "Content-Type" || !body.is_empty() {
            head += &format!("{name}: {value}\r\n");
        }
    }
    if !body.is_empty() {
        head += &format!("Content-Length: {}\r\n", body.len());
    }
    head += "\r\n";

    [head.as_bytes(), body].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    // As an iPhone with iOS 27.2.1 writes them
    const ASKED: &[u8] = b"\
        POST /command RTSP/1.0\r\nContent-Length: 3\r\nCSeq: 6\r\n\r\nabc\
        RECORD rtsp://a/1 RTSP/1.0\r\nCSeq: 5\r\n\r\n";

    #[test]
    fn answers_repeat_the_number() {
        assert_eq!(answer("200 OK", "6", "", &[]), b"RTSP/1.0 200 OK\r\nCSeq: 6\r\n\r\n");
        assert_eq!(
            answer("200 OK", "0", "a/b", b"xy"),
            b"RTSP/1.0 200 OK\r\nCSeq: 0\r\nContent-Type: a/b\r\nContent-Length: 2\r\n\r\nxy");
    }

    #[test]
    fn takes_requests_from_any_parts() {
        let mut data = Vec::new();
        let mut taken = Vec::new();
        for byte in ASKED {
            data.push(*byte);
            taken.extend(take(&mut data).unwrap());
        }

        let request = |method: &str, path: &str, number: &str, body: &[u8]| Request {
            body: body.to_vec(), method: method.to_owned(), number: number.to_owned(), path: path.to_owned() };
        assert_eq!(taken, [request("POST", "/command", "6", b"abc"), request("RECORD", "rtsp://a/1", "5", b"")]);
        assert!(data.is_empty());
    }

    #[test]
    fn what_never_ends_is_refused() {
        assert!(take(&mut vec![b'a'; HEAD + 1]).is_err());
        assert!(take(&mut [vec![b'a'; HEAD + 1], END.to_vec()].concat()).is_err());
        assert!(take(&mut b"POST / RTSP/1.0\r\nContent-Length: 999999\r\n\r\n".to_vec()).is_err());
        assert!(take(&mut b"POST / RTSP/1.0\r\nContent-Length: -1\r\n\r\n".to_vec()).is_err());
    }
}
