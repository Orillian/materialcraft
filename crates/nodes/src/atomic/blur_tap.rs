/// An addressed read from a stored reduction level. Filtered endpoints interpolate
/// two base-level texels using an eight-bit fraction before applying the window weight.
pub struct BlurTap {
    pub level: u32,
    pub first: u32,
    pub second: u32,
    /// None reads the stored texel directly. Some(0) still applies the normalized sampler.
    pub fraction: Option<u32>,
    pub weight: f32,
}
