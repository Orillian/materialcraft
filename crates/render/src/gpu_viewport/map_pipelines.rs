use super::map_kind::MapKind;

/// Host uploads and untextured frames need none of the resident map conversions.
#[derive(Default)]
pub(super) struct MapPipelines {
    module: Option<wgpu::ShaderModule>,
    color: Option<wgpu::ComputePipeline>,
    scalar: Option<wgpu::ComputePipeline>,
    cutout: Option<wgpu::ComputePipeline>,
    color_cutout: Option<wgpu::ComputePipeline>,
}

impl MapPipelines {
    pub(super) fn get(&mut self, device: &wgpu::Device, kind: MapKind) -> &wgpu::ComputePipeline {
        let module = self.module.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Viewport map conversions"),
                source: wgpu::ShaderSource::Wgsl(include_str!("convert.wgsl").into()),
            })
        });
        let (slot, label, entry) = match kind {
            MapKind::Color => (&mut self.color, "Viewport resident plane to texture", "unpack_map"),
            MapKind::Scalar => (&mut self.scalar, "Viewport resident plane to scalar texture", "unpack_scalar_map"),
            MapKind::BaseAlpha | MapKind::Opacity => (&mut self.cutout, "Viewport cutout mask", "unpack_cutout"),
            MapKind::ColorOpacity => (&mut self.color_cutout, "Viewport color cutout mask", "unpack_color_cutout"),
        };
        slot.get_or_insert_with(|| super::pipeline(device, module, label, entry, &[]))
    }

    #[cfg(test)]
    pub(super) fn compiled(&self) -> usize {
        [&self.color, &self.scalar, &self.cutout, &self.color_cutout].into_iter().flatten().count()
    }
}
