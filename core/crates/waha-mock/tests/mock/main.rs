//! Integration tests for `waha-mock` (spec P0-07). Every test starts its own
//! mock on a random port, so they run in parallel.

mod common;

mod auth;
mod binary;
mod chats;
mod determinism;
mod fixtures;
mod gen_fixtures;
mod logging;
mod server;
mod sessions;
mod tenk;
mod ws;
