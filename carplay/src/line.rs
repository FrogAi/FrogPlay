//! A connection that nobody ever waits for: what came is kept until it's whole, and what Linux doesn't take yet goes
//! out later. Once both ends have a secret, it's encrypted.

use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::mem;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV6, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::OwnedFd;
use std::time::Duration;

use crate::linux::{self, Kind, Waits};
use crate::secrecy::Pieces;

// How long the other end may be silent when Linux asks whether it's still there (chosen)
const LIMIT: Duration = Duration::from_secs(10);

/// Where the iPhone opens a line, at a port that it's told
pub struct Door {
    calls: TcpListener,
    line: Option<Line>,
    pieces: Option<Pieces>,
}

pub struct Line {
    /// What came, as the other end meant it. Who reads it takes it out
    pub received: Vec<u8>,

    file: File,
    pieces: Option<Pieces>,

    incoming: Vec<u8>,
    outgoing: Vec<u8>,
}

impl Door {
    pub fn new(pieces: Pieces) -> Self {
        Self { calls: listener((Ipv4Addr::UNSPECIFIED, 0)).unwrap(), line: None, pieces: Some(pieces) }
    }

    /// The line, once it's open
    pub fn line(&mut self) -> Option<&mut Line> {
        self.line.as_mut()
    }

    pub fn port(&self) -> u16 {
        self.calls.local_addr().unwrap().port()
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.calls);
        if let Some(line) = &self.line {
            line.wait(waits);
        }
    }

    /// Lets the iPhone in, once and nobody else, and then does all that the line can do without waiting
    pub fn work(&mut self, iphone: IpAddr) -> io::Result<()> {
        while let Some((stream, from)) = called(&self.calls) {
            if from == iphone && let Some(pieces) = self.pieces.take() {
                self.line = Some(Line::new(stream, Some(pieces)));
            }
        }
        if let Some(line) = &mut self.line {
            while line.read()? {}
            line.write()?;
        }

        Ok(())
    }
}

impl Line {
    pub fn new(file: impl Into<OwnedFd>, pieces: Option<Pieces>) -> Self {
        Self { received: vec![], file: file.into().into(), pieces, incoming: vec![], outgoing: vec![] }
    }

    /// From here on everything is encrypted, both ways, and so is what nobody has taken from `received` yet
    pub fn encrypt(&mut self, mut pieces: Pieces) -> io::Result<()> {
        self.incoming = mem::take(&mut self.received);
        self.received = pieces.open(&mut self.incoming)?;
        self.pieces = Some(pieces);

        Ok(())
    }

    /// Whether everything has gone out
    pub fn is_free(&self) -> bool {
        self.outgoing.is_empty()
    }

    /// Whether there was something, which is in `received` now
    pub fn read(&mut self) -> io::Result<bool> {
        let Some(data) = linux::read(&mut self.file)? else {
            return Ok(false);
        };

        match &mut self.pieces {
            Some(pieces) => {
                self.incoming.extend(data);
                self.received.extend(pieces.open(&mut self.incoming)?);
            }
            None => self.received.extend(data),
        }

        Ok(true)
    }

    /// It goes out with the next `write`
    pub fn send(&mut self, data: &[u8]) {
        match &mut self.pieces {
            Some(pieces) => self.outgoing.extend(pieces.seal(data)),
            None => self.outgoing.extend(data),
        }
    }

    /// How many bytes the other end hasn't confirmed, of a TCP stream
    pub fn unconfirmed(&self) -> usize {
        self.outgoing.len() + linux::unconfirmed(&self.file)
    }

    pub fn wait(&self, waits: &mut Waits) {
        waits.readable(&self.file);
        if !self.is_free() {
            waits.writable(&self.file);
        }
    }

    /// As much as Linux takes now
    pub fn write(&mut self) -> io::Result<()> {
        while !self.is_free() {
            match self.file.write(&self.outgoing) {
                Ok(size) => drop(self.outgoing.drain(..size)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }

        Ok(())
    }
}

/// To someone else. It can be used at once, and what's sent goes out when the other end is there
pub fn call(to: SocketAddrV6) -> io::Result<Line> {
    let stream = TcpStream::from(OwnedFd::from(linux::call(Kind::Car, &linux::place(to))?));
    stream.set_nodelay(true)?;
    linux::end_without_answers(&stream, LIMIT);

    Ok(Line::new(stream, None))
}

/// The next one that called, with its address, if there is one
pub fn called(calls: &TcpListener) -> Option<(OwnedFd, IpAddr)> {
    if !linux::is_readable(calls) {
        return None;
    }

    let (stream, from) = calls.accept().ok()?;
    stream.set_nodelay(true).unwrap();
    stream.set_nonblocking(true).unwrap();
    linux::end_without_answers(&stream, LIMIT);

    Some((stream.into(), from.ip()))
}

/// Open to calls at an address and its port, or at one that Linux picks when it's 0
pub fn listener(address: impl ToSocketAddrs) -> io::Result<TcpListener> {
    let calls = TcpListener::bind(address)?;
    calls.set_nonblocking(true)?;

    Ok(calls)
}
