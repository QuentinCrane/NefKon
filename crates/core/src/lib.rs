//! Shared photo processing and verification for the desktop and headless tools.
#![forbid(unsafe_code)]

pub mod albums;
mod atomic_save;
pub mod auto_tone;
pub mod calibration;
pub mod catalog;
pub mod color;
pub mod decode;
pub mod engine;
pub mod file_ops;
pub mod flexible_color;
pub mod ingest;
#[cfg(any(windows, target_os = "macos"))]
pub mod local_provider;
pub mod looks;
pub mod mask_assets;
pub mod masks;
pub mod native_capabilities;
pub mod native_detail;
pub mod native_raw;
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
