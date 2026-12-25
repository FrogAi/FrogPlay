//! Apple's binary property lists, which say everything on a CarPlay connection that isn't sound or picture. The form is
//! in Apple's CFBinaryPList.c.

use std::collections::BTreeMap;

const BEGIN: &[u8] = b"bplist00";
// At the end: six bytes that aren't used, how long a place and a name are, how many objects there are, which one holds
// the others, and where the list of places begins
const END: usize = 32;

const DATA: u8 = 0x40;
const LETTERS: u8 = 0x50;
const LIST: u8 = 0xa0;
const MAP: u8 = 0xd0;
const NUMBER: u8 = 0x10;
const REAL: u8 = 0x20;
const WIDE_LETTERS: u8 = 0x60;
// In place of a length: it follows as a number
const LONG: u8 = 0xf;

const FALSE: u8 = 8;
const TRUE: u8 = 9;

// How many lists and maps can be inside each other (chosen)
const DEEPEST: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Data(Vec<u8>),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
    /// Also for those that nobody here needs, such as a date
    Nothing,
    /// One of 64 bits without a sign comes as the negative one with the same bits, as an iPhone also writes it
    Number(i64),
    Real(f64),
    Text(String),
}

struct Reader<'data> {
    // How many lists may still begin inside the one that's being read, and how many objects may still be read. A small
    // list can name itself over and over
    deeper: usize,
    left: usize,
    name_size: usize,
    place_size: usize,

    data: &'data [u8],
    places: &'data [u8],
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Self::List(value)
    }
}

impl Value {
    /// What a map has under `name`
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Map(map) => map.get(name),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        match self {
            Self::Map(map) => map.get_mut(name),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Value] {
        match self {
            Self::List(list) => list,
            _ => &[],
        }
    }

    pub fn number(&self) -> Option<i64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl<'data> Reader<'data> {
    // `size` objects from `from` on, each by its name
    fn all(&mut self, from: usize, size: usize) -> Option<Vec<Value>> {
        let names = self.data.get(from..)?.get(..size.checked_mul(self.name_size)?)?;

        self.deeper = self.deeper.checked_sub(1)?;
        let all = names.chunks(self.name_size).map(|name| self.object(unsigned(name)?)).collect();
        self.deeper += 1;

        all
    }

    // How long the object at `place` is, and where what's in it begins
    fn length(&self, place: usize) -> Option<(usize, usize)> {
        let short = self.data.get(place)? & 0xf;
        if short != LONG {
            return Some((short.into(), place + 1));
        }

        let size = 1 << (self.data.get(place + 1)? & 0xf);
        let start = place + 2;
        Some((unsigned(self.data.get(start..start + size)?)?, start + size))
    }

    fn object(&mut self, name: usize) -> Option<Value> {
        self.left = self.left.checked_sub(1)?;

        let place = unsigned(self.places.chunks(self.place_size).nth(name)?)?;
        let first = *self.data.get(place)?;
        let kind = first & 0xf0;
        // A number's length is a power of two
        let short = 1 << (first & 0xf);
        let start = place + 1;
        Some(match kind {
            NUMBER => {
                let bytes = self.data.get(start..start + short)?;
                Value::Number(bytes.iter().fold(0, |number, &byte| number << 8 | i64::from(byte)))
            }
            REAL => {
                let bytes = self.data.get(start..start + short)?;
                match short {
                    4 => Value::Real(f32::from_be_bytes(bytes.try_into().ok()?).into()),
                    _ => Value::Real(f64::from_be_bytes(bytes.try_into().ok()?)),
                }
            }
            DATA => {
                let (size, start) = self.length(place)?;
                Value::Data(self.data.get(start..)?.get(..size)?.to_vec())
            }
            LETTERS => {
                let (size, start) = self.length(place)?;
                Value::Text(String::from_utf8_lossy(self.data.get(start..)?.get(..size)?).into())
            }
            WIDE_LETTERS => {
                let (size, start) = self.length(place)?;
                let bytes = self.data.get(start..)?.get(..size.checked_mul(2)?)?;
                let letters: Vec<_> = bytes.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
                Value::Text(String::from_utf16_lossy(&letters))
            }
            LIST => {
                let (size, start) = self.length(place)?;
                Value::List(self.all(start, size)?)
            }
            MAP => {
                let (size, start) = self.length(place)?;
                let mut both = self.all(start, size.checked_mul(2)?)?;
                let values = both.split_off(size);
                let pairs = both.iter().zip(values);
                Value::Map(pairs.filter_map(|(name, value)| Some((name.text()?.into(), value))).collect())
            }
            _ => match first {
                FALSE => Value::Bool(false),
                TRUE => Value::Bool(true),
                _ => Value::Nothing,
            },
        })
    }
}

pub fn map<const SIZE: usize>(parts: [(&str, Value); SIZE]) -> Value {
    Value::Map(parts.map(|(name, value)| (name.into(), value)).into())
}

pub fn read(data: &[u8]) -> Option<Value> {
    if !data.starts_with(BEGIN) {
        return None;
    }

    let end = data.get(data.len().checked_sub(END)?..)?;
    let (place_size, name_size) = (end[6].into(), end[7].into());
    if !(1..=8).contains(&place_size) || !(1..=8).contains(&name_size) {
        return None;
    }
    let places = data.get(unsigned(&end[24..])?..data.len() - END)?;

    Reader { deeper: DEEPEST, left: data.len(), name_size, place_size, data, places }.object(unsigned(&end[16..24])?)
}

pub fn write(value: &Value) -> Vec<u8> {
    let mut data = BEGIN.to_vec();
    let mut places = Vec::new();
    add(value, &mut data, &mut places);

    let start = data.len() as u64;
    let count = places.len() as u64;
    for place in places {
        data.extend(place.to_be_bytes());
    }
    // Places of 4 bytes and names of 2, and the first object holds the others
    data.extend([0, 0, 0, 0, 0, 0, 4, 2]);
    data.extend([count, 0, start].map(u64::to_be_bytes).concat());

    data
}

// Adds an object with all that's in it, and gives its name
fn add(value: &Value, data: &mut Vec<u8>, places: &mut Vec<u32>) -> [u8; 2] {
    let name = places.len();
    places.push(0);

    let mut object = Vec::new();
    match value {
        Value::Bool(false) => object.push(FALSE),
        Value::Bool(true) => object.push(TRUE),
        Value::Data(bytes) => {
            begin(DATA, bytes.len(), &mut object);
            object.extend(bytes);
        }
        Value::List(list) => {
            begin(LIST, list.len(), &mut object);
            for value in list {
                object.extend(add(value, data, places));
            }
        }
        Value::Map(map) => {
            begin(MAP, map.len(), &mut object);
            for name in map.keys() {
                object.extend(add(&Value::Text(name.clone()), data, places));
            }
            for value in map.values() {
                object.extend(add(value, data, places));
            }
        }
        Value::Nothing => object.push(0),
        Value::Number(number) => write_number(*number, &mut object),
        Value::Real(number) => {
            object.push(REAL | 3);
            object.extend(number.to_be_bytes());
        }
        Value::Text(text) if text.is_ascii() => {
            begin(LETTERS, text.len(), &mut object);
            object.extend(text.as_bytes());
        }
        Value::Text(text) => {
            begin(WIDE_LETTERS, text.encode_utf16().count(), &mut object);
            object.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        }
    }

    places[name] = data.len() as u32;
    data.extend(object);

    (name as u16).to_be_bytes()
}

fn begin(kind: u8, size: usize, object: &mut Vec<u8>) {
    if size < LONG.into() {
        object.push(kind | size as u8);
    } else {
        object.push(kind | LONG);
        write_number(size as i64, object);
    }
}

fn unsigned(bytes: &[u8]) -> Option<usize> {
    let number = bytes.iter().try_fold(0u64, |number, &byte| Some(number.checked_mul(256)? | u64::from(byte)))?;

    number.try_into().ok()
}

// Only one of 8 bytes has a sign
fn write_number(number: i64, object: &mut Vec<u8>) {
    let bytes = number.to_be_bytes();
    let power = match number {
        0..=0xff => 0,
        0x100..=0xffff => 1,
        0x1_0000..=0xffff_ffff => 2,
        _ => 3,
    };
    object.push(NUMBER | power);
    object.extend(&bytes[8 - (1 << power)..]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrecy::tests::hex;

    // Python's plistlib made it: {"a": [True, -2, 300, 1.5], "b": {"c": b"\x01\x02"}, "d": "x" * 20, "e": "é"}
    const PYTHONS: &str = "\
        62706c6973743030d401020304050a0d0e5161516251645165a4060708090913fffffffffffffffe11012c233ff8000000000000d10b0c\
        51634201025f101478787878787878787878787878787878787878786100e90811131517191e1f282b3437393c53000000000000010100\
        0000000000000f00000000000000000000000000000056";

    fn sample() -> Value {
        map([
            ("a", vec![true.into(), Value::Number(-2), Value::Number(300), Value::Real(1.5)].into()),
            ("b", map([("c", Value::Data(vec![1, 2]))])),
            ("d", "x".repeat(20).as_str().into()),
            ("e", "é".into()),
        ])
    }

    #[test]
    fn a_list_in_itself_ends() {
        // The only object is a list of itself. So many bytes let it go on until there's no more stack
        let unused = vec![0; 1 << 17];
        let mut data = [BEGIN, &[LIST | 1, 0], &unused, &[8]].concat();
        let places = data.len() as u64 - 1;
        data.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        data.extend([1, 0, places].map(u64::to_be_bytes).concat());

        assert_eq!(read(&data), None);
    }

    #[test]
    fn it_reads_what_it_writes() {
        assert_eq!(read(&write(&sample())), Some(sample()));

        for number in [0, 255, 256, 65535, 65536, u32::MAX.into(), 1 << 32, i64::MAX, i64::MIN, -1] {
            assert_eq!(read(&write(&number.into())), Some(number.into()));
        }
    }

    #[test]
    fn it_reads_what_python_writes() {
        assert_eq!(read(&hex(PYTHONS)), Some(sample()));
    }

    #[test]
    fn what_is_cut_short_is_nothing() {
        let data = write(&sample());

        for size in 0..data.len() {
            assert_eq!(read(&data[..size]), None);
        }
    }
}
