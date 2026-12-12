pub mod adaptor;
pub mod board;
pub mod daemon;
pub mod engine;
pub mod error;
pub mod material;
pub mod model;
pub mod store;
pub mod template;
pub mod view;

pub use view::mount;

pub fn name() -> &'static str {
    "hanlin"
}
