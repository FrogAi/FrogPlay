//! The recorder's records (docs/recorder.md): what it reads from the dongle, turned into lines of text

use std::collections::HashMap;
use std::fmt;
use std::mem::offset_of;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use libc::sock_filter;

// The links to the car and to the iPhone, and lo's index, which is the same in every network namespace
// (net_namespace.h's LOOPBACK_IFINDEX) (docs/recorder.md)
pub const CAR: &str = "usb0";
pub const LOOPBACK_INDEX: i32 = 1;
pub const PHONE: &str = "wlan0";

// The most flows counted in a minute, and the most flows on the car's and the iPhone's links that have content kept in
// the recorder's whole run (chosen: both full take 332 KB of memory, measured on the dongle's build on 2026-12-20, and
// a CarPlay session should have a few dozen flows)
const FLOWS: usize = 1024;
// How far lo's packets whose content isn't kept are read: RFC 791's longest IPv4 header and RFC 9293's longest TCP
// header, 60 bytes each, which hold more than IPv6's header and UDP's
const HEADERS: u32 = 120;
const HEX: &[u8; 16] = b"0123456789abcdef";
// Each of inotify's events: the watch, the mask, a cookie and the name's length, then the name (inotify(7))
const INOTIFY_HEADER: usize = size_of::<libc::inotify_event>();
// Linux's numbers for IPv4 and IPv6 as the link layer's type (if_ether.h)
const IPV4: u16 = libc::ETH_P_IP as u16;
const IPV6: u16 = libc::ETH_P_IPV6 as u16;
// How much of each flow on the car's and the iPhone's links has its content kept (docs/recorder.md)
const KEPT_PER_FLOW: usize = 8 << 10;
// Ottocast's own ports on lo whose content is kept: commands, touch and buttons, iAP2 (docs/recorder.md)
const KEPT_PORTS: [u16; 3] = [38185, 38301, 38302];
const MINUTE: u64 = 60 * SECOND;
/// Times are in microseconds
pub const SECOND: u64 = 1_000_000;
// Linux's numbers for TCP and UDP (in.h), and TCP's flags for FIN and RST, and for SYN (RFC 9293)
const TCP: u8 = libc::IPPROTO_TCP as u8;
const TCP_CLOSED: u8 = 0x05;
const TCP_OPENED: u8 = 0x02;
const UDP: u8 = libc::IPPROTO_UDP as u8;

// Seconds to the microsecond, as every record's time is written, written straight into the record
struct Clock(u64);

impl fmt::Display for Clock {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}.{:06}", self.0 / SECOND, self.0 % SECOND)
    }
}

#[derive(Default)]
struct Flow {
    bytes: u64,
    first: u64,
    last: u64,
    longest_gap: u64,
    packets: u64,
}

/// Each minute's flows, and past the most, the rest of that minute together as one, and how much content each flow on
/// the car's and the iPhone's links has had kept
#[derive(Default)]
pub struct Flows {
    minute_end: Option<u64>,

    counted: HashMap<(u64, Option<Key>), Flow>,
    kept: HashMap<Key, usize>,
}

impl Flows {
    /// The packet's record when its content is kept or it opens or closes a TCP connection, else counts it in its flow
    pub fn add(&mut self, time: u64, link: &str, packet: &Packet) -> Option<String> {
        let opens_or_closes = packet.key.kind == Kind::Tcp && packet.flags & (TCP_CLOSED | TCP_OPENED) != 0;

        let content = self.kept(link, packet);
        if !content.is_empty() || opens_or_closes {
            let mut text = format!("{link} {} {} {:02x}", key_text(&packet.key), packet.size, packet.flags);
            text.reserve(1 + 2 * content.len());
            if !content.is_empty() {
                text.push(' ');
            }
            for &byte in content {
                hex(&mut text, byte);
            }
            return Some(text);
        }

        let minute = time / MINUTE;
        let slot;
        if self.counted.len() < FLOWS || self.counted.contains_key(&(minute, Some(packet.key))) {
            slot = (minute, Some(packet.key));
        } else {
            slot = (minute, None);
        }
        let flow = self.counted.entry(slot).or_insert_with(|| Flow {first: time, last: time, ..Flow::default()});
        flow.longest_gap = flow.longest_gap.max(time - flow.last);
        flow.bytes += packet.size as u64;
        flow.last = time;
        flow.packets += 1;
        self.minute_end.get_or_insert((minute + 1) * MINUTE);

        None
    }

    /// The records of the flows whose minute has ended by this time
    pub fn due(&mut self, time: u64, link_name: impl Fn(i32) -> String) -> Vec<String> {
        let mut records = Vec::new();
        self.counted.retain(|&(minute, key), flow| {
            if minute == time / MINUTE {
                return true;
            }

            let text;
            if let Some(key) = key {
                text = format!("{} {}", link_name(key.link), key_text(&key));
            } else {
                text = String::from("other");
            }
            records.push(format!("{text} {} {} {} {} {}", flow.packets, flow.bytes, Clock(flow.first),
                Clock(flow.last), Clock(flow.longest_gap)));
            false
        });

        // What's left is this minute's
        if self.counted.is_empty() {
            self.minute_end = None;
        } else {
            self.minute_end = Some((time / MINUTE + 1) * MINUTE);
        }

        records
    }

    fn kept<'a>(&mut self, link: &str, packet: &Packet<'a>) -> &'a [u8] {
        let key = &packet.key;
        if key.link == LOOPBACK_INDEX {
            if KEPT_PORTS.contains(&key.destination.1) || KEPT_PORTS.contains(&key.source.1) {
                return packet.content;
            }
            return &[];
        }
        // Only content takes one of the flows' places
        if packet.content.is_empty() || link != CAR && link != PHONE {
            return &[];
        }
        if self.kept.len() >= FLOWS && !self.kept.contains_key(key) {
            return &[];
        }

        let had = self.kept.entry(*key).or_default();
        if *had >= KEPT_PER_FLOW {
            return &[];
        }
        *had += packet.content.len();

        packet.content
    }

    /// When the minute of the flows being counted ends
    pub fn next_due(&self) -> Option<u64> {
        self.minute_end
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Key {
    out: bool,

    link: i32,

    destination: (IpAddr, u16),
    source: (IpAddr, u16),

    kind: Kind,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Kind {
    Ip(u8),
    Link(u16),
    Tcp,
    Udp,
}

/// What the recorder reads of a packet. Its size is in bytes from its IP header on
pub struct Packet<'a> {
    flags: u8,
    size: usize,

    content: &'a [u8],

    key: Key,
}

/// Printable ASCII stays as it is, and every other byte and the backslash become \x and two hex digits
pub fn escape(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for &byte in bytes {
        if (0x20..0x7f).contains(&byte) && byte != b'\\' {
            text.push(byte as char);
        } else {
            text.push_str("\\x");
            hex(&mut text, byte);
        }
    }

    text
}

/// A kernel event: its fields, which the kernel ends each with a zero byte, separated by spaces, with a space inside a
/// field written as \x20 too, so each space between them ends a field
pub fn event(bytes: &[u8]) -> String {
    let fields: Vec<String> = bytes.split(|&byte| byte == 0).filter(|field| !field.is_empty())
        .map(|field| escape(field).replace(' ', "\\x20")).collect();

    fields.join(" ")
}

/// The names in what inotify gives in one read, each without the zero bytes that pad it, and whether Linux's queue of
/// events overflowed, so some were lost (inotify(7))
pub fn file_events(bytes: &[u8]) -> (Vec<&[u8]>, bool) {
    let mut overflowed = false;
    let mut names = Vec::new();
    let mut rest = bytes;
    while let Some((header, after)) = rest.split_first_chunk::<INOTIFY_HEADER>() {
        let field = |at: usize| u32::from_ne_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let size = field(offset_of!(libc::inotify_event, len)) as usize;
        let name = after.get(..size).unwrap_or(after);

        overflowed |= field(offset_of!(libc::inotify_event, mask)) & libc::IN_Q_OVERFLOW != 0;
        names.push(&name[..name.iter().position(|&byte| byte == 0).unwrap_or(name.len())]);
        rest = after.get(size..).unwrap_or_default();
    }

    (names, overflowed)
}

fn hex(text: &mut String, byte: u8) {
    text.push(HEX[(byte >> 4) as usize] as char);
    text.push(HEX[(byte & 0x0f) as usize] as char);
}

// The source, the destination, the protocol, the size its header gives and what follows the header
fn ipv4(bytes: &[u8]) -> Option<(IpAddr, IpAddr, u8, usize, &[u8])> {
    let header = (*bytes.first()? & 0x0f) as usize * 4;
    let size = u16::from_be_bytes([*bytes.get(2)?, *bytes.get(3)?]) as usize;
    let destination = *bytes.get(16..)?.first_chunk::<4>()?;
    let source = *bytes.get(12..)?.first_chunk::<4>()?;
    let payload = bytes.get(header.max(20)..size.min(bytes.len()))?;

    // A fragment after the first carries no TCP or UDP header
    let rest: &[u8];
    if u16::from_be_bytes([bytes[6], bytes[7]]) & 0x1fff != 0 {
        rest = &[];
    } else {
        rest = payload;
    }

    Some((Ipv4Addr::from(source).into(), Ipv4Addr::from(destination).into(), bytes[9], size, rest))
}

// As ipv4 gives them. The size its header gives is its payload's, after its own 40 bytes
fn ipv6(bytes: &[u8]) -> Option<(IpAddr, IpAddr, u8, usize, &[u8])> {
    let size = 40 + u16::from_be_bytes([*bytes.get(4)?, *bytes.get(5)?]) as usize;
    let destination = *bytes.get(24..)?.first_chunk::<16>()?;
    let source = *bytes.get(8..)?.first_chunk::<16>()?;

    Some((Ipv6Addr::from(source).into(), Ipv6Addr::from(destination).into(), bytes[6], size,
        bytes.get(40..size.min(bytes.len()))?))
}

// What a flow is: its way, its kind and both its ends, the sender's first
fn key_text(key: &Key) -> String {
    let kind;
    match key.kind {
        Kind::Ip(protocol) => kind = format!("ip-{protocol}"),
        Kind::Link(link_kind) => kind = format!("link-{link_kind:04x}"),
        Kind::Tcp => kind = "tcp".into(),
        Kind::Udp => kind = "udp".into(),
    }
    let way;
    if key.out {
        way = "out";
    } else {
        way = "in";
    }

    format!("{way} {kind} {} {}", SocketAddr::from(key.source), SocketAddr::from(key.destination))
}

/// The packet socket's filter, in Linux's classic BPF (Documentation/networking/filter.txt). lo shows each packet going
/// out and again as it arrives, so its packets going out are left out, and its IPv4 and IPv6 packets are read only as
/// far as their headers, apart from TCP's and UDP's to or from the ports whose content is kept. Every other packet is
/// read whole
pub fn lo_filter() -> Vec<sock_filter> {
    let instruction = |code: u32, k: u32| sock_filter {code: code as u16, jf: 0, jt: 0, k};
    // A jump from the check at `at` to `matched` when A holds the value, else to `other`
    let check = |at: usize, value: u32, matched: usize, other: usize| sock_filter {
        code: (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16, jf: (other - at - 1) as u8,
        jt: (matched - at - 1) as u8, k: value};
    let ancillary = |field: i32| (libc::SKF_AD_OFF + field) as u32;
    // Where the ends land: after the 16 instructions below, then for each port a load and a check of each kept port
    let headers = 16 + 2 * (1 + KEPT_PORTS.len());
    let left_out = headers + 1;
    let whole = headers + 2;

    let mut filter = vec![
        instruction(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, ancillary(libc::SKF_AD_IFINDEX)),
        check(1, LOOPBACK_INDEX as u32, 2, whole),
        instruction(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, ancillary(libc::SKF_AD_PKTTYPE)),
        check(3, u32::from(libc::PACKET_OUTGOING), left_out, 4),
        instruction(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, ancillary(libc::SKF_AD_PROTOCOL)),
        check(5, u32::from(IPV6), 12, 6),
        check(6, u32::from(IPV4), 7, whole),
        // IPv4's protocol, then the size of its header in X
        instruction(libc::BPF_LD | libc::BPF_B | libc::BPF_ABS, 9),
        check(8, u32::from(TCP), 10, 9),
        check(9, u32::from(UDP), 10, headers),
        instruction(libc::BPF_LDX | libc::BPF_B | libc::BPF_MSH, 0),
        instruction(libc::BPF_JMP | libc::BPF_JA, 4),
        // IPv6's next header, then the size of its header in X
        instruction(libc::BPF_LD | libc::BPF_B | libc::BPF_ABS, 6),
        check(13, u32::from(TCP), 15, 14),
        check(14, u32::from(UDP), 15, headers),
        instruction(libc::BPF_LDX | libc::BPF_W | libc::BPF_IMM, 40),
    ];
    // The source port, then the destination port, each against the kept ports, which TCP and UDP both put first
    for at in [0, 2] {
        filter.push(instruction(libc::BPF_LD | libc::BPF_H | libc::BPF_IND, at));
        for port in KEPT_PORTS {
            filter.push(check(filter.len(), u32::from(port), whole, filter.len() + 1));
        }
    }
    filter.extend([instruction(libc::BPF_RET | libc::BPF_K, HEADERS), instruction(libc::BPF_RET | libc::BPF_K, 0),
        instruction(libc::BPF_RET | libc::BPF_K, u32::MAX)]);

    filter
}

/// One entry of Android's logger, as its driver gives it, one a read, to a reader that never asked for another version:
/// a 20-byte header whose first field is the payload's length (logger.h's logger_entry; its second field read 0 on the
/// dongle, 2026-12-20), then the priority, the tag and the message. Gives nothing for part of an entry
pub fn log_entry(bytes: &[u8]) -> Option<String> {
    let (header, rest) = bytes.split_first_chunk::<20>()?;
    let field = |at: usize| i32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    let payload = rest.get(..u16::from_le_bytes([header[0], header[1]]) as usize)?;

    let priority = payload.first().copied().unwrap_or_default();

    let mut parts = payload.get(1..).unwrap_or_default().splitn(3, |&byte| byte == 0);

    let tag = escape(parts.next().unwrap_or_default());
    let message = escape(parts.next().unwrap_or_default());

    Some(format!("{}.{:09} {} {} {priority} {tag}: {message}", field(12), field(16), field(4), field(8)))
}

/// What a packet is, from its link's index, its way, the link layer's type and what was read of what follows the link's
/// own header: IPv4, or IPv6 with no extension headers, and then TCP's or UDP's header (RFC 791, 8200, 9293 and 768)
pub fn packet(link: i32, out: bool, link_kind: u16, bytes: &[u8]) -> Packet<'_> {
    let nowhere = (IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
    let mut packet = Packet {flags: 0, size: bytes.len(), content: &[], key: Key {out, link, destination: nowhere,
        source: nowhere, kind: Kind::Link(link_kind)}};

    let addresses;
    match link_kind {
        IPV4 => addresses = ipv4(bytes),
        IPV6 => addresses = ipv6(bytes),
        _ => addresses = None,
    }
    let Some((source, destination, protocol, ip_size, rest)) = addresses else {
        return packet;
    };
    packet.key.destination.0 = destination;
    packet.key.kind = Kind::Ip(protocol);
    packet.key.source.0 = source;
    // As its IP header gives it, so padding the link added isn't counted, and no more than came. lo's packets are the
    // dongle's own, and most are read only as far as their headers (lo_filter), so theirs is their header's
    if link == LOOPBACK_INDEX {
        packet.size = ip_size;
    } else {
        packet.size = ip_size.min(bytes.len());
    }

    // TCP's or UDP's kind, header size and flags. TCP's header gives its own size, at least 20 bytes, and its flags
    let transport;
    match protocol {
        TCP => transport = rest.get(12..14).map(|field| (Kind::Tcp, (field[0] >> 4) as usize * 4, field[1]))
            .filter(|&(_, header, _)| header >= 20),
        UDP => transport = Some((Kind::Udp, 8, 0)),
        _ => transport = None,
    }
    let Some((kind, header, flags)) = transport.filter(|&(_, header, _)| rest.len() >= header) else {
        return packet;
    };

    packet.content = &rest[header..];
    packet.flags = flags;
    packet.key.destination.1 = u16::from_be_bytes([rest[2], rest[3]]);
    packet.key.kind = kind;
    packet.key.source.1 = u16::from_be_bytes([rest[0], rest[1]]);

    packet
}

/// A record's line: its time, its source, then the record (docs/recorder.md)
pub fn record(time: u64, source: &str, text: &str) -> String {
    format!("{} {source} {text}\n", Clock(time))
}

/// Whether this is the car's whole /info as Ottocast saves it: the length of the answer in 4 bytes, low byte first,
/// then the answer, which is more than nothing and all there (docs/recorder.md)
pub fn whole_info(bytes: &[u8]) -> bool {
    let Some((length, answer)) = bytes.split_first_chunk::<4>() else {
        return false;
    };
    let length = u32::from_le_bytes(*length) as usize;

    length > 0 && answer.len() == length
}

#[cfg(test)]
mod tests {
    use super::*;

    // One of inotify's events, its name padded with zero bytes to 16 (inotify(7))
    fn inotify_event(mask: u32, name: &[u8]) -> Vec<u8> {
        let mut bytes = [1i32.to_ne_bytes(), mask.to_ne_bytes(), 0u32.to_ne_bytes(), 16u32.to_ne_bytes()].concat();
        bytes.extend(name);
        bytes.resize(INOTIFY_HEADER + 16, 0);

        bytes
    }

    // An IPv4 packet from 10.0.0.1 to 10.0.0.2 for this protocol, with RFC 791's header with no options
    fn ipv4_packet(protocol: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0x45, 0];
        bytes.extend((20 + payload.len() as u16).to_be_bytes());
        bytes.extend([0, 0, 0, 0, 64, protocol, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2]);
        bytes.extend(payload);

        bytes
    }

    // An IPv4 packet for TCP from 10.0.0.1:1000 to 10.0.0.2:7000 with these flags and no content
    fn ipv4_tcp(flags: u8) -> Vec<u8> {
        ipv4_packet(TCP, &[0x03, 0xe8, 0x1b, 0x58, 0, 0, 0, 0, 0, 0, 0, 0, 0x50, flags, 0, 0, 0, 0, 0, 0])
    }

    // An IPv4 packet for UDP from 10.0.0.1 to 10.0.0.2, between these ports
    fn ipv4_udp(ports: [u16; 2], content: &[u8]) -> Vec<u8> {
        let mut bytes = ports[0].to_be_bytes().to_vec();
        bytes.extend(ports[1].to_be_bytes());
        bytes.extend((8 + content.len() as u16).to_be_bytes());
        bytes.extend([0, 0]);
        bytes.extend(content);

        ipv4_packet(UDP, &bytes)
    }

    #[test]
    fn a_fragment_after_the_first_has_no_ports() {
        let mut bytes = ipv4_udp([1000, 7000], b"");
        bytes[7] = 1;

        let packet = packet(2, false, IPV4, &bytes);

        assert_eq!(key_text(&packet.key), "in ip-17 10.0.0.1:0 10.0.0.2:0");
    }

    #[test]
    fn a_packet_that_isnt_ip_is_counted_by_its_link_layers_type() {
        let mut flows = Flows::default();

        // ARP's type (if_ether.h)
        flows.add(0, "usb0", &packet(2, false, 0x0806, &[0; 28]));
        let records = flows.due(MINUTE, |_| "usb0".into());

        assert_eq!(records, ["usb0 in link-0806 0.0.0.0:0 0.0.0.0:0 1 28 0.000000 0.000000 0.000000"]);
    }

    #[test]
    fn each_minute_counts_its_own_packets() {
        let bytes = ipv4_udp([1000, 7000], b"data");
        let mut flows = Flows::default();

        for time in [MINUTE - 3, MINUTE - 1, MINUTE] {
            flows.add(time, "lo", &packet(1, false, IPV4, &bytes));
        }
        let due = flows.next_due();
        let records = flows.due(MINUTE, |_| "lo".into());

        assert_eq!(due, Some(MINUTE));
        assert_eq!(records, ["lo in udp 10.0.0.1:1000 10.0.0.2:7000 2 64 59.999997 59.999999 0.000002"]);
        assert_eq!(flows.next_due(), Some(2 * MINUTE));
    }

    #[test]
    fn escape_keeps_printable_ascii_and_writes_the_rest_in_hex() {
        assert_eq!(escape(b"a b\\c\n\xff~"), "a b\\x5cc\\x0a\\xff~");
    }

    #[test]
    fn event_fields_are_separated_by_spaces_and_a_space_inside_one_is_escaped() {
        assert_eq!(event(b"add@/devices/x\0HID_NAME=a b\0\0"), "add@/devices/x HID_NAME=a\\x20b");
    }

    #[test]
    fn file_events_give_each_name_and_whether_events_were_lost() {
        let mut bytes = inotify_event(libc::IN_CLOSE_WRITE, b"lyHidDes.bin");
        bytes.extend(inotify_event(libc::IN_MOVED_TO, b"iapinfo.bin"));
        let overflow = inotify_event(libc::IN_Q_OVERFLOW, b"");

        assert_eq!(file_events(&bytes), (vec![&b"lyHidDes.bin"[..], b"iapinfo.bin"], false));
        assert_eq!(file_events(&overflow), (vec![&b""[..]], true));
    }

    #[test]
    fn flows_on_the_cars_and_the_iphones_links_take_a_place_for_content_only() {
        let mut flows = Flows::default();

        // Every place's worth of flows with no content, then one with content
        for port in 0..FLOWS as u16 {
            flows.add(0, "usb0", &packet(2, true, IPV4, &ipv4_udp([1000, port], b"")));
        }
        let record = flows.add(0, "usb0", &packet(2, true, IPV4, &ipv4_udp([1000, 9000], b"data")));

        assert!(record.is_some_and(|text| text.ends_with(" 64617461")));
    }

    #[test]
    fn flows_past_the_most_are_counted_together_and_keep_no_content() {
        let mut flows = Flows::default();

        let mut kept = 0;
        for port in 0..=FLOWS as u16 {
            if flows.add(0, "usb0", &packet(2, true, IPV4, &ipv4_udp([1000, port], b"data"))).is_some() {
                kept += 1;
            }
        }
        for port in 0..=FLOWS as u16 {
            flows.add(0, "lo", &packet(1, false, IPV4, &ipv4_udp([1000, port], b"")));
        }
        let records = flows.due(MINUTE, |_| "lo".into());

        assert_eq!(kept, FLOWS);
        assert_eq!(records.len(), FLOWS + 1);
        assert_eq!(records.iter().filter(|record| record.starts_with("other 2 56 ")).count(), 1);
    }

    #[test]
    fn lo_keeps_the_content_to_and_from_ottocasts_own_ports() {
        let mut flows = Flows::default();

        // Commands, touch and buttons, and iAP2, each way, then picture (docs/recorder.md)
        let kept = [[1000, 38185], [38185, 1000], [1000, 38301], [38301, 1000], [1000, 38302], [38302, 1000],
            [1000, 38187]].map(|ports| {
            let record = flows.add(0, "lo", &packet(1, false, IPV4, &ipv4_udp(ports, b"data")));
            record.is_some_and(|text| text.ends_with(" 64617461"))
        });

        assert_eq!(kept, [true, true, true, true, true, true, false]);
    }

    #[test]
    fn lo_packets_read_as_far_as_their_headers_have_their_whole_size() {
        let bytes = ipv4_udp([1000, 38190], &[0; 1000]);

        // What lo_filter leaves of it, on lo and on another link
        let sizes = [1, 2].map(|link| packet(link, false, IPV4, &bytes[..HEADERS as usize]).size);

        assert_eq!(sizes, [1028, 120]);
    }

    #[test]
    fn log_entry_needs_the_whole_entry() {
        let mut entry = vec![9, 0, 0, 0];
        entry.extend([1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0]);
        entry.extend(b"\x03tag\0hi\n\0");

        assert_eq!(log_entry(&entry), Some("3.000000004 1 2 3 tag: hi\\x0a".into()));
        assert_eq!(log_entry(&entry[..28]), None);
    }

    #[test]
    fn packet_reads_ipv6_and_tcp() {
        let mut bytes = vec![0x60, 0, 0, 0, 0, 24, 6, 64];
        bytes.extend([0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        bytes.extend([0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        bytes.extend([0x03, 0xe8, 0x1b, 0x58, 0, 0, 0, 0, 0, 0, 0, 0, 0x50, 0x02, 0, 0, 0, 0, 0, 0]);
        bytes.extend(b"data");
        // Padding the link added
        bytes.extend([0; 6]);

        let packet = packet(3, true, IPV6, &bytes);

        assert_eq!(key_text(&packet.key), "out tcp [fe80::1]:1000 [fe80::2]:7000");
        assert_eq!((packet.content, packet.flags, packet.size), (&b"data"[..], 0x02, 64));
    }

    #[test]
    fn padding_after_the_ip_packet_isnt_counted() {
        let mut bytes = ipv4_udp([1000, 7000], b"");
        // Up to Ethernet's shortest frame, 46 bytes after its header (IEEE 802.3)
        bytes.extend([0; 18]);

        let packet = packet(2, false, IPV4, &bytes);

        assert_eq!(packet.size, 28);
    }

    #[test]
    fn tcp_packets_that_open_or_close_a_connection_are_recorded() {
        let mut flows = Flows::default();

        // FIN, SYN, RST, then an ACK alone (RFC 9293)
        let recorded = [0x01, 0x02, 0x04, 0x10].map(|flags| {
            flows.add(0, "lo", &packet(1, false, IPV4, &ipv4_tcp(flags))).is_some()
        });

        assert_eq!(recorded, [true, true, true, false]);
    }

    #[test]
    fn whole_info_needs_all_of_an_answer_and_nothing_past_it() {
        let info = [5, 0, 0, 0, b'/', b'i', b'n', b'f', b'o'];
        let mut longer = info.to_vec();
        longer.push(0);

        // Whole, cut short, with a byte past its end, with an empty answer, and cut inside its length
        let whole = [&info[..], &info[..8], &longer, &[0; 4], &info[..3]].map(whole_info);

        assert_eq!(whole, [true, false, false, false, false]);
    }
}
