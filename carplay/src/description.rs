//! What the iPhone is told about the car (`/info`): all that the car says about itself, with our own IDs, sound formats
//! and none of its limits.

use crate::names::{FEATURES, VERSION};
use crate::plist::{Value, map};
use crate::streams::{MAIN, MUSIC, OVER};

// Formats, one bit for each: unpacked ones that every iPhone of long ago has too, Opus with 16, 24 and 48 kHz, and
// AAC-LC with 48. The numbers are LIVI's, and CatPlay's and xcertplay's lists of the bits agree
const AAC: i64 = 0x80_0000;
const OPUS: i64 = 0x7000_0000;
const UNPACKED: i64 = 0xc3fc;
const UNPACKED_SPEECH: i64 = 0x4154;
const UNPACKED_MUSIC: i64 = 0x8000;

// What goes with abilities that streams.rs never agrees to. An iPhone that finds one of them here ends the session
// (LIVI's issue 484)
const NEVER_AGREED: [&str; 3] = ["hevcInfo", "mainBufferedInfo", "vehicleStateProtocolInfo"];

/// `car` is its own answer to the same question, and `claims` is what it has a hold on by now. `device` is our Wi-Fi's
/// address and `bluetooth` our Bluetooth's, both in letters, and `id` is the one that we pair with
pub fn tell(car: &Value, claims: &[Value], device: &str, bluetooth: &str, id: &str) -> Value {
    let Value::Map(mut said) = car.clone() else {
        panic!("the car's description isn't one");
    };

    let ours = map([
        ("audioFormats", formats()),
        ("audioLatencies", latencies()),
        ("bluetoothIDs", vec![bluetooth.into()].into()),
        ("deviceID", device.into()),
        ("features", FEATURES.into()),
        // Only the car could want them, so ours leaves them out
        ("limitedUI", false.into()),
        ("limitedUIElements", vec![].into()),
        ("macAddress", device.into()),
        ("modes", modes(claims)),
        ("pi", id.into()),
        ("sourceVersion", VERSION.into()),
        // An iPhone with iOS 27.2.1 has always seen these in CarPlay without a cable, in CatPlay's log
        ("keepAliveLowPower", true.into()),
        ("keepAliveSendStatsAsBody", false.into()),
    ]);
    if let Value::Map(ours) = ours {
        said.extend(ours);
    }

    said.retain(|name, _| !NEVER_AGREED.contains(&name.as_str()));
    // A second screen is one of those abilities too
    if let Some(Value::List(displays)) = said.get_mut("displays") {
        displays.truncate(1);
    }

    Value::Map(said)
}

// Each kind of sound has a packed format, since wireless CarPlay needs one (WWDC 2017, session 717). What the iPhone
// may send and what it takes from the microphone are the same for calls and Siri: one format serves both ways
fn formats() -> Value {
    let list = [
        (MAIN, "compatibility", UNPACKED, UNPACKED_SPEECH),
        (OVER, "compatibility", UNPACKED, 0),
        (MAIN, "default", OPUS | UNPACKED, OPUS | UNPACKED_SPEECH),
        (MAIN, "alert", OPUS | UNPACKED, 0),
        (MAIN, "media", UNPACKED_MUSIC, 0),
        (MAIN, "telephony", OPUS | UNPACKED_SPEECH, OPUS | UNPACKED_SPEECH),
        (MAIN, "speechRecognition", OPUS | UNPACKED_SPEECH, OPUS | UNPACKED_SPEECH),
        (OVER, "default", OPUS | UNPACKED, 0),
        (MUSIC, "media", AAC, 0),
    ];

    Value::List(list.map(|(kind, name, out, back)| {
        let format = map([("audioOutputFormats", out.into()), ("audioType", name.into()), ("type", kind.into())]);
        match format {
            Value::Map(mut format) if back != 0 => {
                format.insert("audioInputFormats".into(), back.into());
                Value::Map(format)
            }
            format => format,
        }
    }).into())
}

// None, until what the car adds is measured
fn latencies() -> Value {
    Value::List([MAIN, OVER, MUSIC].map(|kind| {
        map([("inputLatencyMicros", 0.into()), ("outputLatencyMicros", 0.into()), ("type", kind.into())])
    }).into())
}

// Whose the screen (1) and the sound (2) are: the iPhone's (1) and the car's (2), and either may take the sound at any
// time (100). An iPhone with iOS 27.2.1 took it like this from CatPlay. What the car holds right now is beside it, as
// an iPhone with a cable hears it from the car
fn modes(claims: &[Value]) -> Value {
    let state = |id: i64| map([("appStateID", id.into()), ("state", false.into())]);

    map([
        ("appStates", vec![state(2), state(3), map([("appStateID", 1.into()), ("speechMode", (-1).into())])].into()),
        ("initialPermanentEntity", vec![
            map([("permanentEntity", 1.into()), ("resourceID", 1.into())]),
            map([
                ("borrowConstraint", 100.into()), ("permanentEntity", 2.into()), ("resourceID", 2.into()),
                ("takeConstraint", 100.into())]),
        ].into()),
        ("reasonStr", "".into()),
        ("resources", claims.to_vec().into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(car: &Value) -> Value {
        tell(car, &["held".into()], "02:00:00:00:00:01", "02:00:00:00:00:02", "id")
    }

    #[test]
    fn every_kind_of_sound_has_a_packed_format() {
        let said = told(&map([("audioFormats", vec![].into())]));

        for format in said.get("audioFormats").unwrap().list() {
            let (kind, name) = (format.get("type").unwrap(), format.get("audioType").unwrap().text().unwrap());
            let out = format.get("audioOutputFormats").unwrap().number().unwrap();
            // Music has its own stream without a cable
            let is_other_way = name == "compatibility" || (kind, name) == (&MAIN.into(), "media");
            assert!(is_other_way || out & (AAC | OPUS) != 0, "{format:?}");
        }
    }

    #[test]
    fn it_says_only_what_the_iphone_may_know() {
        let said = told(&map([
            ("displays", vec!["first".into(), "second".into()].into()), ("hevcInfo", map([])),
            ("limitedUI", true.into()), ("oemIconLabel", "kept".into()), ("vehicleStateProtocolInfo", map([]))]));

        assert_eq!(said.get("displays"), Some(&vec!["first".into()].into()));
        assert_eq!(said.get("limitedUI"), Some(&false.into()));
        assert_eq!(said.get("modes").unwrap().get("resources"), Some(&vec!["held".into()].into()));
        assert_eq!(said.get("oemIconLabel"), Some(&"kept".into()));
        assert_eq!(said.get("hevcInfo").or(said.get("vehicleStateProtocolInfo")), None);
    }
}
