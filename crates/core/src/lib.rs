//! Shared photo processing and verification for the desktop and headless tools.
#![forbid(unsafe_code)]

pub mod catalog;
pub mod decode;
pub mod nikon;
pub mod output;
pub mod render;
pub mod verify;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub type Rgb16 = image::ImageBuffer<image::Rgb<u16>, Vec<u16>>;
