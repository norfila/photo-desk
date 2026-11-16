use std::collections::BTreeMap;
use std::sync::Arc;

pub type Metadata = BTreeMap<String, String>;

#[derive(Clone)]
pub struct AnimationFrame {
    pub pixels: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub delay_ms: u32,
}

#[derive(Clone)]
pub struct Decoded {
    pub pixels: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub original_size: [u32; 2],
    pub metadata: Metadata,
    pub histogram: [[u32; 256]; 3],
    pub preview: bool,
    pub frames: Vec<AnimationFrame>,
    pub elapsed_ms: f64,
    pub format: String,
}

impl Decoded {
    pub fn byte_size(&self) -> usize {
        self.pixels.len()
            + self
                .frames
                .iter()
                .map(|frame| frame.pixels.len())
                .sum::<usize>()
    }
}
