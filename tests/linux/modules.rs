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

// Loads all that's in /modules, in the order of their names, which linux/build.sh gave them
pub fn load_modules() {
    let mut modules: Vec<_> = fs::read_dir("/modules").unwrap().map(|entry| entry.unwrap().path()).collect();
    modules.sort();

    for module in modules {
        let file = File::open(&module).unwrap();
        let start = Instant::now();
        // Linux only reads the file and the empty options, while it loads
        let result = unsafe { syscall(FINIT_MODULE, file.as_raw_fd(), c"".as_ptr(), 0 as c_int) };
        assert!(result == 0, "{module:?}: {}", io::Error::last_os_error());
        println!("{} loaded in {} ms", module.display(), start.elapsed().as_millis());
    }
}
