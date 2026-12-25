//! The drivers that are files of their own beside Linux.

use std::ffi::{c_int, c_long};
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::time::Instant;

// From Linux's arch/arm/tools/syscall.tbl
const FINIT_MODULE: c_long = 379;

unsafe extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
}

/// Loads all that's in the folder, in the order of their names, which linux/build.sh gave them
pub fn load(folder: &str) {
    let start = Instant::now();
    let mut drivers: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    drivers.sort();

    for driver in drivers {
        let file = File::open(&driver).unwrap();
        // Linux only reads the file and the empty options, while it loads
        let result = unsafe { syscall(FINIT_MODULE, file.as_raw_fd(), c"".as_ptr(), 0 as c_int) };
        let error = io::Error::last_os_error();
        // They're all there already when this program was started again
        assert!(result == 0 || error.kind() == io::ErrorKind::AlreadyExists, "{driver:?}: {error}");
    }

    println!("the drivers are loaded, in {} ms", start.elapsed().as_millis());
}
