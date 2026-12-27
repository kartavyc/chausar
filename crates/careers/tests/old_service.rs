//! Not a test: writes the old service's seven databases, with the invented people of
//! `common::steady`, into a folder, for the walk through a running engine (`tests/engine/move.py`).
//! It runs only when that script asks:
//!
//!     CAREERS_OLD_TO=<folder> CAREERS_OLD_DAYS=<n> cargo test -p chausar-careers --test old_service -- --ignored
//!
//! The folder holds the service as it was at ten o'clock on the morning of day n (0 is Monday
//! 5 January 2026, the clock the script gives the engine).

mod common;

#[test]
#[ignore = "run by tests/engine/move.py"]
fn write_old_service() {
    let to = std::path::PathBuf::from(std::env::var("CAREERS_OLD_TO").expect("CAREERS_OLD_TO"));
    let days: i64 = std::env::var("CAREERS_OLD_DAYS").map_or(0, |d| d.parse().expect("a number of days"));
    let h = common::steady::steady();
    for day in 1..=days {
        common::steady::work(&h, day);
    }
    std::fs::create_dir_all(&to).unwrap();
    for f in std::fs::read_dir(h.path()).unwrap() {
        let f = f.unwrap();
        std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
    }
}
