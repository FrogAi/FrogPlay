//! Plays the car on two pretend USB ports, with the dongle's own cable to the car in the same Linux. It's the first
//! program of a Linux built with swap.options, run with `dummy_hcd.num=2 <the car's wait>`, in milliseconds. The cable
//! gets the second port, and the car comes back on the first, with a half of the accessory protocol and a network as
//! the Lexus has them. The first time it leaves by itself, and the second time the dongle's turn ends while it's there.
//! One that comes too late asks for USB recovery then, as the PC does.

#[path = "../../carplay/src/cable.rs"]
mod cable;
#[path = "../../carplay/src/clock_chip.rs"]
mod clock_chip;
#[allow(dead_code)]
#[path = "../../carplay/src/dongle.rs"]
mod dongle;
mod gadget;
#[allow(dead_code)]
#[path = "../../carplay/src/linux.rs"]
mod linux;
#[allow(dead_code)]
#[path = "../../carplay/src/networks.rs"]
mod networks;
#[path = "../../carplay/src/pose.rs"]
mod pose;
#[path = "../../carplay/src/set_up.rs"]
mod set_up;
#[path = "../../carplay/src/usb.rs"]
mod usb;

use std::ffi::c_int;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{Ipv6Addr, SocketAddrV6, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, io, iter, thread};

use clock_chip::ClockChip;
use dongle::Port;
use linux::Kind;
use networks::{CarNetwork, HOTSPOT};

const APPLE: &str = "05ac";
// A made-up maker
const CAR: &str = "0002";

// The accessory protocol's interface with its two ends, for slow and then for fast USB, and no names, in the form of
// Linux's include/uapi/linux/usb/functionfs.h
const INTERFACE: [u8; 9] = [9, 4, 0, 0, 2, 255, 240, 0, 0];
const SLOW: [u8; 14] = [7, 5, 0x81, 2, 64, 0, 0, 7, 5, 2, 2, 64, 0, 0];
const FAST: [u8; 14] = [7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0];
const DESCRIPTION: [u32; 5] = [3, 20 + 2 * 23, 3, 3, 3];
const NAMES: [u32; 4] = [2, 16, 0, 0];

// As much as ten seconds of CarPlay's pictures (chosen)
const FILM: usize = 4 << 20;
// How long anything may take (chosen)
const LIMIT: Duration = Duration::from_secs(5);

// USBDEVFS_CONTROL, from Linux's include/uapi/linux/usbdevice_fs.h
const ASK: c_int = 0xc010_5500u32 as c_int;

#[repr(C)]
struct Question {
    direction: u8,
    what: u8,
    value: u16,
    index: u16,
    size: u16,
    milliseconds: u32,
    data: *mut u8,
}

struct Car {
    // Puts it on its port
    port: PathBuf,

    from_dongle: File,
    to_dongle: File,

    // Linux takes the interface away when nobody has it open
    _control: File,
}

impl Car {
    fn new() -> Self {
        // carplay takes any network but this one for the car's, and here the car's own end is in the same Linux
        let network = ["ifname", &HOTSPOT.replace('0', "%d")];
        let port = gadget::make_gadget(CAR, &[("ffs.functionfs", None), ("ncm.0", Some(network))]);

        fs::create_dir("/dev/accessory").unwrap();
        set_up::mount_at(c"/dev/accessory", c"functionfs");
        let open = |name| File::options().read(true).write(true).open(Path::new("/dev/accessory").join(name)).unwrap();
        let mut control = open("ep0");
        let bytes = |numbers: &[u32]| numbers.iter().flat_map(|number| number.to_le_bytes()).collect::<Vec<_>>();
        control.write_all(&[&bytes(&DESCRIPTION), INTERFACE.as_slice(), &SLOW, &INTERFACE, &FAST].concat()).unwrap();
        control.write_all(&bytes(&NAMES)).unwrap();

        Self { port, from_dongle: open("ep2"), to_dongle: open("ep1"), _control: control }
    }

    fn come(&self) {
        fs::write(&self.port, "dummy_udc.0").unwrap();
    }

    fn leave(&self) {
        // An empty name takes it off its port
        fs::write(&self.port, "\n").unwrap();
    }

    // Says what each end gets at once
    fn talk(&mut self, turn: &mut File) {
        for size in [512, 6, 1500] {
            self.to_dongle.write_all(&vec![1; size]).unwrap();
            let parts = parts_of(size, || {
                let mut data = None;
                gadget::wait_until(LIMIT, || {
                    data = linux::read(turn).unwrap();
                    data.is_some()
                });
                data.expect("the dongle got nothing").len()
            });
            println!("the car sent {size} bytes, which came as {parts:?}");

            turn.write_all(&vec![2; size]).unwrap();
            // Nothing says that more follows, so a car reads one packet at a time
            let parts = parts_of(size, || self.from_dongle.read(&mut [0; 512]).unwrap());
            println!("the dongle sent {size} bytes, which came as {parts:?}");
        }
    }
}

// What a car asks the device itself, with up to four bytes for the answer
fn ask(iphone: &File, direction: u8, what: u8, value: u16, size: u16) {
    let mut data = [0; 4];
    let question = Question { direction, what, value, index: 0, size, milliseconds: 1000, data: data.as_mut_ptr() };
    // Linux writes no more than `size` says, which is never more than there is
    let got = unsafe { linux::ioctl(iphone.as_raw_fd(), ASK, &question) };
    if got < 0 {
        println!("the car asked {direction:02x}.{what:02x} and got {}", io::Error::last_os_error());
    } else {
        println!("the car asked {direction:02x}.{what:02x} and got {:02x?}", &data[..got as usize]);
    }
}

// Once Linux has set it up
fn device(maker: &str) -> Option<PathBuf> {
    fs::read_dir("/sys/bus/usb/devices").unwrap().map(|device| device.unwrap().path()).find(|device| {
        fs::read_to_string(device.join("idVendor")).is_ok_and(|text| text.trim() == maker)
            && fs::read_to_string(device.join("bConfigurationValue")).is_ok_and(|text| !text.trim().is_empty())
    })
}

// How much Linux has thrown away in place of sending it to the car
fn dropped() -> u32 {
    fs::read_to_string("/sys/class/net/usb0/statistics/tx_dropped").unwrap().trim().parse().unwrap()
}

fn open(iphone: &Path) -> File {
    let [bus, number] =
        ["busnum", "devnum"].map(|what| says(iphone, what).parse::<u32>().unwrap());

    File::options().read(true).write(true).open(format!("/dev/bus/usb/{bus:03}/{number:03}")).unwrap()
}

fn parts_of(size: usize, mut next: impl FnMut() -> usize) -> Vec<usize> {
    let mut left = size;

    iter::from_fn(|| {
        let part = (left > 0).then(&mut next)?;
        left -= part;
        Some(part)
    }).collect()
}

fn says(device: &Path, what: &str) -> String {
    fs::read_to_string(device.join(what)).unwrap().trim().into()
}

// Over the car's network, with its number, to the car's end of it
fn send_film(number: u32) {
    let addresses = fs::read_to_string("/proc/net/if_inet6").unwrap();
    let address = &addresses.lines().find(|line| line.ends_with(HOTSPOT)).unwrap()[..32];
    let car = Ipv6Addr::from(u128::from_str_radix(address, 16).unwrap());
    let calls = TcpListener::bind((Ipv6Addr::UNSPECIFIED, 0)).unwrap();
    let port = calls.local_addr().unwrap().port();
    let before = dropped();

    let sender = thread::spawn(move || {
        TcpStream::connect(SocketAddrV6::new(car, port, 0, number)).unwrap().write_all(&vec![3; FILM]).unwrap();
    });
    let mut film = vec![];
    calls.accept().unwrap().0.read_to_end(&mut film).unwrap();
    sender.join().unwrap();

    println!("{} bytes of a film came, and Linux dropped {} packets", film.len(), dropped() - before);
}

fn main() {
    set_up::set_up();
    set_up::mount_at(c"/sys/kernel/config", c"configfs");
    networks::use_addresses_at_once();
    let comes = Duration::from_millis(env::args().nth(1).unwrap().parse().unwrap());
    let mut car = Car::new();

    // The emulator has the dongle's own port too, with nothing on it
    let turns = cable::run(Port::new("dummy_udc.1".into()), "0123456789abcdef0123456789abcdef01234567");
    gadget::wait_until(Duration::MAX, || device(APPLE).is_some());

    let iphone = device(APPLE).unwrap();
    println!(
        "the car sees {}, {}, {}", says(&iphone, "manufacturer"), says(&iphone, "product"), says(&iphone, "serial"));
    for part in fs::read(iphone.join("descriptors")).unwrap().chunks(64) {
        println!("description {}", part.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    }

    for configuration in ["1", "3", "4", "2"] {
        fs::write(iphone.join("bConfigurationValue"), configuration).unwrap();
        println!("configuration {}, {}", says(&iphone, "bConfigurationValue"), says(&iphone, "configuration"));
    }

    let file = open(&iphone);
    // The third is what Windows asks an iPhone again and again, which cars don't
    for (direction, what, value, size) in [
        (0xc0, 0x53, 0, 4), (0x40, 0x40, 500, 0), (0xc0, 0x45, 0, 4), (0xc0, 0x45, 0, 4)] {
        ask(&file, direction, what, value, size);
    }

    for leaves in [true, false] {
        let iphone = device(APPLE).unwrap();
        let file = open(&iphone);
        ask(&file, 0xc0, 0x53, 0, 4);
        ask(&file, 0x40, 0x51, 1, 0);
        gadget::wait_until(Duration::MAX, || !iphone.exists());
        println!("the iPhone left");

        let mut turn = None;
        gadget::wait_until(Duration::MAX, || {
            turn = linux::accepted(&turns);
            turn.is_some()
        });
        let mut turn = turn.unwrap().0;
        thread::sleep(comes);
        car.come();
        if linux::read(&mut turn).is_err() {
            println!("the turn was over before the car came");
            gadget::wait_until(Duration::MAX, || device(APPLE).is_some());
            println!("the iPhone is back");

            // As `init` leaves it once a start is good. The restart comes before the wait is over
            ClockChip::open().set(clock_chip::RECOVERY, 0);
            ask(&open(&device(APPLE).unwrap()), 0x40, 0xee, 0, 0);
            thread::sleep(LIMIT);
            return;
        }

        // Its own end has to be there too
        let own = says(&Path::new("/sys/class/net").join(HOTSPOT), "ifindex").parse().unwrap();
        linux::open_at(Kind::Networks, &networks::ADDRESS_NEWS).write_all(&networks::switch_on(own)).unwrap();
        let start = Instant::now();
        // One that's there already counts too. In the drives of tests/carplay/test_drive.py it comes later
        assert!(gadget::wait_until(LIMIT, || Path::new("/sys/class/net/usb0").exists()), "Linux never saw the network");
        let mut network = CarNetwork::new();
        let mut there = None;
        assert!(gadget::wait_until(LIMIT, || {
            there = network.work().unwrap();
            there.is_some()
        }), "the network never came");
        println!("the network was there after {} ms", start.elapsed().as_millis());
        let (number, _) = there.unwrap();

        car.talk(&mut turn);
        send_film(number);
        if leaves {
            car.leave();
            assert!(gadget::wait_until(LIMIT, || linux::read(&mut turn).is_err()), "the turn goes on");
            println!("the turn ended with the car");
        } else {
            // It's still there, and takes nothing anymore
            turn.write_all(&[2; 6]).unwrap();
        }
        drop(turn);

        gadget::wait_until(Duration::MAX, || device(APPLE).is_some());
        println!("the iPhone is back");
    }
}
