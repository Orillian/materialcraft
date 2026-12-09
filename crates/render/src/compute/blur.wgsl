// A pass reduces one axis into successive nonoverlapping regions of the pyramid.
// Pixel values use the host's exact normalized floats, including between the two axes.
struct Settings {
    width: u32, height: u32, channels: u32, horizontal: u32,
    level: u32, reduce: u32, maximum: u32, scale: f32,
}
@group(0) @binding(0) var<uniform> s: Settings;
@group(0) @binding(1) var<storage, read_write> pyramid: array<f32>;
@group(0) @binding(2) var<storage, read_write> output_plane: array<f32>;
@group(0) @binding(3) var<storage, read> windows: array<u32>;
@group(0) @binding(4) var<storage, read> unorm16: array<f32>;

fn index(level: u32, along: u32, across: u32, channel: u32) -> u32 {
    let doubled = 2u * s.width * s.height;
    let base = doubled - (doubled >> level);
    let pixel = select(along * s.width + across, across * (s.width >> level) + along, s.horizontal != 0u);
    return (base + pixel) * s.channels + channel;
}

fn texel_level(value: f32) -> u32 {
    let scaled = clamp(value, 0.0, 1.0) * 65535.0;
    let whole = u32(scaled);
    return whole + u32(scaled - f32(whole) >= 0.5);
}

const DIRECT_TEXEL = 0xffffffffu;

fn read_tap(offset: u32, across: u32, channel: u32) -> f32 {
    let level = windows[offset];
    let a = pyramid[index(level, windows[offset + 1u], across, channel)];
    let fraction = windows[offset + 3u];
    if fraction == DIRECT_TEXEL { return a; }
    let b = pyramid[index(level, windows[offset + 2u], across, channel)];
    return unorm16[(texel_level(a) * (256u - fraction) + texel_level(b) * fraction + 128u) >> 8u];
}

@compute @workgroup_size(8, 8)
fn blur(@builtin(global_invocation_id) id: vec3<u32>) {
    let along = select(id.y, id.x, s.horizontal != 0u);
    let across = select(id.x, id.y, s.horizontal != 0u);
    let length = select(s.height, s.width, s.horizontal != 0u);
    let lines = select(s.width, s.height, s.horizontal != 0u);
    if along >= (length >> s.level) || across >= lines { return; }

    for (var channel = 0u; channel < s.channels; channel++) {
        if s.reduce != 0u {
            let a = texel_level(pyramid[index(s.level - 1u, 2u * along, across, channel)]);
            let b = texel_level(pyramid[index(s.level - 1u, 2u * along + 1u, across, channel)]);
            let average = unorm16[(a + b + 1u) >> 1u];
            pyramid[index(s.level, along, across, channel)] = store_channel(average);
        } else {
            var tap = windows[along];
            let end = windows[along + 1u];
            var sum = read_tap(tap, across, channel) * bitcast<f32>(windows[tap + 4u]);
            for (tap += 5u; tap < end; tap += 5u) {
                sum = fma(read_tap(tap, across, channel), bitcast<f32>(windows[tap + 4u]), sum);
            }
            output_plane[index(0u, along, across, channel)] = store_channel(sum * s.scale);
        }
    }
}
