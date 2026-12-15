//! Integration tests for `waha-mock` (specs P0-07, P0-08, M1-14 and M3-02). Every
//! test starts its own mock on a random port, so they run in parallel.

mod common;

mod auth;
mod binary;
mod builders;
mod chats;
mod determinism;
mod faults;
mod fixtures;
mod foreign;
mod gen_fixtures;
mod logging;
mod media;
mod people;
mod presence;
mod request_log;
mod scoped_key;
mod server;
mod sessions;
mod tenk;
mod ws;
