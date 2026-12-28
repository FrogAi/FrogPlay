//! What `carplay` prints when `init` has to do something, since `init` reads all that's printed

/// The car can see an iPhone, the hotspot is open, and Bluetooth answers
pub const READY: &str = "the dongle is ready";
pub const RUNS: &str = "the car shows the iPhone";
/// Once a minute while a car or an iPhone is there, and what they are comes behind it
pub const TIMINGS: &str = "timings";
/// The error comes behind it
pub const TURN_ENDS: &str = "the car's turn ends";
