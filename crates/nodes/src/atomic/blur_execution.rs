/// Host-observed work for a completed device operation. Upload bytes count the input plane;
/// the immutable normalization table, uniforms and sampling tables are separate.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlurExecution {
    pub adapter: String,
    pub dispatches: u32,
    pub input_upload_bytes: u64,
    /// Bytes of distinct input planes that were already resident on the device.
    pub reused_input_bytes: u64,
    pub readback_bytes: u64,
    pub window_uploads: u32,
    pub setup_ms: f64,
    pub encode_ms: f64,
    pub submit_to_host_ms: f64,
    /// Device timestamp interval from the first reduction through the last filter pass.
    pub device_pass_ms: Option<f64>,
}
