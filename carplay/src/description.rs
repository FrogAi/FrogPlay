//! What the iPhone is told about the car (`/info`): all that the car says about itself, with our own IDs, icon and
//! sound formats.

use crate::names::{FEATURES, VERSION};
use crate::plist::{Value, map};
use crate::streams::{MAIN, MUSIC, OVER};
use crate::touchpad::Touchpad;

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
/// address and `bluetooth` our Bluetooth's, both in letters, and `id` is the one that we pair with. `icons` are the
/// ones for our page, by how wide and high they are. With full access the iPhone hears that the car limits nothing
pub fn tell(
    car: &Value, claims: &[Value], device: &str, bluetooth: &str, id: &str, icons: &[(i64, Vec<u8>)],
    has_full_access: bool) -> Value {
    let Value::Map(mut said) = car.clone() else {
        panic!("the car's description isn't one");
    };

    let ours = map([
        ("audioFormats", formats()),
        ("audioLatencies", latencies()),
        ("bluetoothIDs", vec![bluetooth.into()].into()),
        ("deviceID", device.into()),
        ("features", FEATURES.into()),
        // An iPhone with iOS 27.2.1 has always seen both of these in CarPlay without a cable, in CatPlay's log
        ("keepAliveLowPower", true.into()),
        ("keepAliveSendStatsAsBody", false.into()),
        ("macAddress", device.into()),
        ("modes", modes(claims)),
        ("pi", id.into()),
        ("sourceVersion", VERSION.into()),
    ]);
    if let Value::Map(ours) = ours {
        said.extend(ours);
    }

    if has_full_access {
        said.insert("limitedUI".into(), false.into());
    }
    println!("the iPhone hears that the car limits it: {:?}", said.get("limitedUI"));

    // It's in the place of the car's own, so a car where nobody could move the page keeps that
    if Touchpad::of(car).is_some() {
        said.retain(|name, _| !name.starts_with("oemIcon"));
        if let Value::Map(icon) = icon(icons) {
            said.extend(icon);
        }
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

// As the Lexus says its own. The iPhone rounds the corners
fn icon(icons: &[(i64, Vec<u8>)]) -> Value {
    let icons: Vec<_> = icons.iter().map(|(size, picture)| {
        map([
            ("heightPixels", (*size).into()),
            ("imageData", Value::Data(picture.clone())),
            ("prerendered", true.into()),
            ("widthPixels", (*size).into()),
        ])
    }).collect();

    map([("oemIconLabel", "Dongle".into()), ("oemIconVisible", 1.into()), ("oemIcons", icons.into())])
}

// What the car adds isn't measured, so none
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
                ("borrowConstraint", 100.into()),
                ("permanentEntity", 2.into()),
                ("resourceID", 2.into()),
                ("takeConstraint", 100.into()),
            ])].into()),
        ("reasonStr", "".into()),
        ("resources", claims.to_vec().into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(car: &Value) -> Value {
        tell(car, &["held".into()], "02:00:00:00:00:01", "02:00:00:00:00:02", "id", &[(120, vec![7])], true)
    }

    #[test]
    fn a_car_whose_page_can_move_shows_our_icon() {
        let control = |name: &str| map([("name", name.into()), ("uuid", name.into())]);
        let controls = vec![control("SingleTouch Touchpad"), control("Touchpad Button")];
        let said = told(&map([("hidDevices", controls.into()), ("oemIcon", 1.into()), ("oemIconLabel", "car".into())]));

        assert_eq!((said.get("oemIcon"), said.get("oemIconLabel")), (None, Some(&"Dongle".into())));
        assert_eq!(said.get("oemIcons").unwrap().list()[0].get("imageData"), Some(&Value::Data(vec![7])));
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
            ("displays", vec!["first".into(), "second".into()].into()),
            ("hevcInfo", map([])),
            ("limitedUI", true.into()),
            ("limitedUIElements", vec!["musicLists".into()].into()),
            ("oemIconLabel", "kept".into()),
            ("vehicleStateProtocolInfo", map([])),
        ]));

        assert_eq!(said.get("displays"), Some(&vec!["first".into()].into()));
        assert_eq!(said.get("limitedUI"), Some(&false.into()));
        assert_eq!(said.get("limitedUIElements"), Some(&vec!["musicLists".into()].into()));
        assert_eq!(said.get("modes").unwrap().get("resources"), Some(&vec!["held".into()].into()));
        assert_eq!(said.get("oemIconLabel"), Some(&"kept".into()));
        assert_eq!(said.get("hevcInfo").or(said.get("vehicleStateProtocolInfo")), None);
    }
}
