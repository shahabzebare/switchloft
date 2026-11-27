//! `waha-mock` binary: prints its version for now. The server arrives with P0-07.

fn main() {
    println!("{} {}", waha_mock::crate_name(), env!("CARGO_PKG_VERSION"));
}
