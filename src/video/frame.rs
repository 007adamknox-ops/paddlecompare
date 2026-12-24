use std::sync::Arc;

/// A decoded frame as tightly packed RGBA8 (no row padding).
/// Pixel data is reference-counted so caches can hand out frames cheaply.
#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub data: Arc<Vec<u8>>,
}

impl RgbaFrame {
    #[cfg_attr(not(any(feature = "ffmpeg", test)), allow(dead_code))]
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Self {
        debug_assert_eq!(data.len(), width as usize * height as usize * 4);
        Self {
            width,
            height,
            data: Arc::new(data),
        }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.data
    }
}
