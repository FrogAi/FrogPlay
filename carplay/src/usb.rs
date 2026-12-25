//! The car as our USB device: its end of the accessory protocol, through Linux's usbfs. Its network has a driver in
//! Linux. The numbers are from usbdevice_fs.h and chapter 9 of USB 2.0.

use std::collections::VecDeque;
use std::ffi::{c_int, c_uchar, c_uint, c_void};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::ptr;

use crate::linux::{self, Waits};

/// How Linux names the interface for the accessory protocol: of the maker's own kind, 240 of those
pub const ACCESSORY: &str = "INTERFACE=255/240/0";
const CLASS: [u8; 3] = [255, 240, 0];

/// What descriptions are about, by USB 2.0, table 9-5
pub const ENDPOINT: u8 = 5;
pub const INTERFACE: u8 = 4;
// Of an endpoint: the bit of its address that says that it's for us, and its kind
const FOR_US: u8 = 0x80;
const BULK: u8 = 2;

const CLAIM: c_int = 0x8004_550fu32 as c_int;
const REAP: c_int = 0x4000_550d | (size_of::<*const c_void>() as c_int) << 16;
const SUBMIT: c_int = 0x8000_550au32 as c_int | (size_of::<Transfer>() as c_int) << 16;
const KIND: c_uchar = 3;

// As long as one packet on the cable. Linux gives a longer transfer back only when a shorter packet ends it, and the
// car may well send 512 bytes and nothing behind them
const PACKET: usize = 512;
// The longest packet of the accessory protocol
const LONGEST: usize = 64 << 10;

pub struct Usb {
    file: File,
    // Linux fills them in, and a transfer that's under way stays where it is
    reading: Box<Transfer>,
    sending: Box<Transfer>,

    incoming: Vec<u8>,
    outgoing: Vec<u8>,
}

struct Ends {
    interface: c_uint,

    from_car: u8,
    to_car: u8,
}

// Linux's usbdevfs_urb
#[repr(C)]
struct Transfer {
    kind: c_uchar,
    endpoint: c_uchar,
    status: c_int,
    flags: c_uint,
    data: *mut u8,
    size: c_int,
    done: c_int,
    first: c_int,
    packets: c_int,
    errors: c_int,
    signal: c_uint,
    note: *mut c_void,
}

impl Usb {
    /// `device` is its place under /sys
    pub fn open(device: &str) -> io::Result<Self> {
        let number = |name| -> io::Result<u32> {
            fs::read_to_string(format!("/sys{device}/{name}"))?.trim().parse().map_err(io::Error::other)
        };
        let name = format!("/dev/bus/usb/{:03}/{:03}", number("busnum")?, number("devnum")?);
        let mut file = File::options().read(true).write(true).open(name)?;
        let mut description = Vec::new();
        file.read_to_end(&mut description)?;
        let Ends { interface, from_car, to_car } =
            ends(&description).ok_or(io::Error::other("the car has no accessory protocol"))?;

        // Linux only reads the number
        check(unsafe { linux::ioctl(file.as_raw_fd(), CLAIM, &interface) })?;

        Ok(Self {
            file,
            reading: Transfer::new(from_car),
            sending: Transfer::new(to_car),

            incoming: vec![0; PACKET],
            outgoing: vec![],
        })
    }

    /// Hands everything on, both ways and one packet at a time, until `turn` ends or the car is gone
    pub fn pass(&mut self, turn: &mut File) -> io::Result<()> {
        let mut is_sending = false;
        let mut packet = vec![0; LONGEST];
        let mut waiting = VecDeque::new();
        submit(&self.file, &mut self.reading, &mut self.incoming)?;

        loop {
            while let Some(done) = self.reap()? {
                if ptr::eq(done, &*self.sending) {
                    is_sending = false;
                    self.sending.result()?;
                } else {
                    let size = self.reading.result()?;
                    if size != 0 {
                        turn.write_all(&self.incoming[..size])?;
                    }
                    submit(&self.file, &mut self.reading, &mut self.incoming)?;
                }
            }
            // Also while the car takes nothing, since the turn can end then. There are never more than the few packets
            // that the protocol lets go without an answer
            loop {
                match turn.read(&mut packet) {
                    Ok(0) => return Ok(()),
                    Ok(size) => waiting.push_back(packet[..size].to_vec()),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) => return Err(error),
                }
            }
            if !is_sending && let Some(next) = waiting.pop_front() {
                self.outgoing = next;
                submit(&self.file, &mut self.sending, &mut self.outgoing)?;
                is_sending = true;
            }

            // Linux says that it can be written to when a transfer is done
            let mut waits = Waits::default();
            waits.writable(&self.file);
            waits.readable(turn);
            waits.wait();
        }
    }

    // The next transfer that's done
    fn reap(&self) -> io::Result<Option<*const Transfer>> {
        let mut done = ptr::null();
        // Linux fills in the place of one of our two, and that one itself with its data
        let result = check(unsafe { linux::ioctl(self.file.as_raw_fd(), REAP, &mut done) });

        match result {
            Ok(()) => Ok(Some(done)),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Transfer {
    fn new(endpoint: u8) -> Box<Self> {
        Box::new(Self {
            kind: KIND,
            endpoint,
            status: 0,
            flags: 0,
            data: ptr::null_mut(),
            size: 0,
            done: 0,
            first: 0,
            packets: 0,
            errors: 0,
            signal: 0,
            note: ptr::null_mut(),
        })
    }

    // How many bytes went
    fn result(&self) -> io::Result<usize> {
        match self.status {
            0 => Ok(self.done as usize),
            code => Err(io::Error::from_raw_os_error(-code)),
        }
    }
}

fn check(result: c_int) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(())
}

// Each part of a `description` begins with its length and what it's about. An interface's endpoints follow it
fn ends(mut description: &[u8]) -> Option<Ends> {
    let mut interface = None;
    let mut from_car = None;
    let mut to_car = None;
    while let Some((&size, _)) = description.split_first() {
        let (part, rest) = description.split_at_checked(size.max(2).into())?;
        description = rest;
        match part[1] {
            INTERFACE if interface.is_some() => break,
            INTERFACE if part.get(5..8)? == CLASS => interface = Some(part[2].into()),
            ENDPOINT if interface.is_some() && part.get(3)? & 3 == BULK => {
                if part[2] & FOR_US != 0 {
                    from_car.get_or_insert(part[2]);
                } else {
                    to_car.get_or_insert(part[2]);
                }
            }
            _ => {}
        }
    }

    Some(Ends { interface: interface?, from_car: from_car?, to_car: to_car? })
}

// Gives a transfer to Linux. What it says about the last one is in the way
fn submit(file: &File, transfer: &mut Transfer, data: &mut [u8]) -> io::Result<()> {
    transfer.data = data.as_mut_ptr();
    transfer.size = data.len() as c_int;

    // Both stay where they are until it's done: they belong to `Usb`, and only `reap` has Linux write to them
    check(unsafe { linux::ioctl(file.as_raw_fd(), SUBMIT, transfer) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_accessory_protocol() {
        let interface = |number, class: [u8; 3]| [9, INTERFACE, number, 0, 2, class[0], class[1], class[2], 0];
        let endpoint = |address, kind| [7, ENDPOINT, address, kind, 0, 2, 0];
        let description = [
            &[4, 1, 0, 2], interface(0, [2, 13, 0]).as_slice(), &endpoint(0x81, BULK), &interface(3, CLASS),
            &endpoint(0x82, 3), &endpoint(0x83, BULK), &endpoint(4, BULK), &interface(4, [255; 3]), &endpoint(5, BULK)]
            .concat();

        let Ends { interface, from_car, to_car } = ends(&description).unwrap();
        assert_eq!((interface, from_car, to_car), (3, 0x83, 4));
        assert!(ends(&description[..30]).is_none());
    }
}
