/// Geometry is independent of pixel values, format and the length of the other axis.
pub(super) struct WindowBuffer {
    pub length: u32,
    pub reach: f32,
    pub tile: bool,
    pub buffer: wgpu::Buffer,
}
