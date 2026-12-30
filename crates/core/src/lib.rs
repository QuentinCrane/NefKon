//! Shared photo processing and verification for the desktop and headless tools.
#![forbid(unsafe_code)]

pub mod albums;
pub mod calibration;
pub mod catalog;
pub mod color;
pub mod decode;
pub mod engine;
pub mod file_ops;
pub mod ingest;
pub mod looks;
pub mod native_raw;
pub mod native_capabilities;
pub mod native_detail;
#[cfg(windows)]
pub mod local_provider;
pub mod flexible_color;
pub mod nikon;
pub mod output;
pub mod photo;
pub mod preferences;
pub mod printing;
pub mod recipe;
pub mod render;
pub mod verify;
pub mod xmp;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub type Rgb16 = image::ImageBuffer<image::Rgb<u16>, Vec<u16>>;

pub mod video;
