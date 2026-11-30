/// Release version: the VERSION environment variable at build time
/// (`just release` sets it), or the Cargo package version.
pub const VERSION: &str = match option_env!("VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

pub mod admin;
pub mod bot;
pub mod game;
pub mod map;
pub mod mode;
pub mod persist;
pub mod protocol;
pub mod rating;
pub mod rng;
pub mod server;
pub mod sim;
pub mod vehicle;
