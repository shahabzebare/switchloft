//! Integration tests for `waha-mock` (specs P0-07, P0-08, M1-14, M2-01 and
//! M3-02). Every test starts its own mock on a random port, so they run in
//! parallel.

mod common;

mod api_client;
mod auth;
mod binary;
mod builders;
mod chats;
mod determinism;
mod errors;
mod faults;
mod files;
mod fixtures;
mod foreign;
mod gen_fixtures;
mod lifecycle;
mod logging;
mod media;
mod pairing;
mod people;
mod presence;
mod request_log;
mod scenarios;
mod scoped_actions;
mod scoped_key;
mod send;
mod server;
mod sessions;
mod tenk;
mod ws;
