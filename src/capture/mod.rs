#[cfg(feature = "app")]
pub mod desktop;
pub mod dxgi;
pub mod screen;
pub use screen::{GdiCapture, ScreenCapture, capture_screen, capture_screen_bgra, crop_bgra};
