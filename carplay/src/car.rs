//! Stands in for the car, until we have a session with it: a program at the other end of a socket gets the iPhone's
//! screen, and says what the iPhone is told.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::line::Line;
use crate::linux::Waits;
use crate::wireless::Session;

// How long a command is, in front of it
const LENGTH: usize = 4;

pub struct Car {
    line: Line,
}

impl Car {
    pub fn new(socket: &Path) -> Self {
        let stream = UnixStream::connect(socket).unwrap();
        stream.set_nonblocking(true).unwrap();

        Self { line: Line::new(stream, None) }
    }

    pub fn wait(&self, waits: &mut Waits) {
        self.line.wait(waits);
    }

    pub fn work(&mut self, session: &mut Session) -> io::Result<()> {
        while self.line.read()? {}
        while let Some(size) = self.line.received.first_chunk::<LENGTH>() {
            let end = LENGTH.saturating_add(u32::from_le_bytes(*size) as usize);
            if self.line.received.len() < end {
                break;
            }
            let command: Vec<_> = self.line.received.drain(..end).skip(LENGTH).collect();
            session.tell(&command);
        }

        self.line.write()?;
        while self.line.is_free() && let Some(packet) = session.picture() {
            self.line.send(&packet);
            self.line.write()?;
        }

        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use std::os::unix::net::UnixListener;
    use std::{env, fs, process};

    use super::*;

    /// With the program's end of the socket
    pub fn pair() -> (Car, UnixStream) {
        let socket = env::temp_dir().join(format!("carplay-car-{}", process::id()));
        let calls = UnixListener::bind(&socket).unwrap();
        let car = Car::new(&socket);
        fs::remove_file(socket).unwrap();

        (car, calls.accept().unwrap().0)
    }
}
